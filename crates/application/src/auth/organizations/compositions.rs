//! Composições, insumos, BDI e incidências (issue 17; decisão 0015).
//!
//! - composições e conjuntos de parâmetros são da empresa e usam as permissões de catálogo
//!   da issue 16: Consultar catálogos lê; Preparar edições de catálogo prepara rascunhos;
//!   Revisar e disponibilizar edições publica, desde que não tenha editado o rascunho;
//! - toda composição lê preços de uma edição disponibilizada escolhida; unidade diferente
//!   da do item exige conversão registrada no catálogo para aquele código;
//! - a composição filha é fixada na revisão publicada; ciclo direto ou indireto é recusado
//!   com o caminho, aqui e no banco;
//! - revisão publicada não muda; o cálculo de cada conjunto publicado é registrado ao
//!   publicar e o banco confere o preço unitário;
//! - custo informado substitui a fórmula: as linhas ficam como apoio e não são somadas.
use super::*;
use canteiro_contracts::compositions::*;
use canteiro_contracts::forms::{DecimalKind, format_decimal_pt_br, parse_decimal_pt_br};
use canteiro_domain::catalog::{CatalogAbilities, CatalogCapability, Competence};
use canteiro_domain::composition::{
    self as rules, ApplyMode, ComponentCategory, CompositionError, CompositionInput,
    CompositionKind, Conversion, CostMemory, CostMode, Distance, EquipmentUse, Graph,
    IncidenceBase, Line, LineKind, PriceBasis, PriceParameters, ServicePrice,
};
use canteiro_domain::decimal::{
    Coefficient, ExactDecimal, Factor, Money, Percent, Quantity, UnitPrice,
};
use canteiro_domain::units::MeasureUnit;
use canteiro_persistence::catalogs::{Saved, StoredConversion, StoredEdition, StoredItem};
use canteiro_persistence::compositions::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

/// Limite de composições recalculadas numa publicação de conjunto (decisão 0015, P6).
const RECALC_LIMIT: usize = 500;

fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Forbidden, code, message)
}
fn unavailable_composition() -> AuthError {
    forbidden(
        "composition_unavailable",
        "Composição ou conjunto de parâmetros não encontrado nesta empresa ou fora do seu acesso. Atualize a lista; para consultar, peça ao administrador a permissão Consultar catálogos.",
    )
}
fn manage_denied() -> AuthError {
    forbidden(
        "composition_manage_denied",
        "Sua conta não pode preparar composições nem parâmetros nesta empresa. Peça ao administrador a permissão Preparar edições de catálogo. Nada foi gravado.",
    )
}
fn review_denied() -> AuthError {
    forbidden(
        "composition_review_denied",
        "Sua conta não pode publicar composições nem parâmetros. Peça ao administrador a permissão Revisar e disponibilizar edições. Nada foi gravado.",
    )
}
fn segregation() -> AuthError {
    forbidden(
        "composition_segregation",
        "Outra pessoa com a permissão de revisão precisa publicar esta revisão. Quem editou o rascunho não o publica, mesmo com as duas permissões. Nada foi gravado.",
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
        "Outra pessoa alterou esta revisão depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
fn conflict(code: &'static str, message: impl Into<std::borrow::Cow<'static, str>>) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, code, message)
}
fn input(message: impl std::fmt::Display) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{message} Nada foi gravado."),
    )
}
fn rule(error: CompositionError) -> AuthError {
    let code = match error {
        CompositionError::Cycle { .. } => "composition_cycle",
        _ => "invalid_input",
    };
    AuthError::new(
        AuthErrorKind::InvalidInput,
        code,
        format!("{error} Nada foi gravado."),
    )
}
/// Recusa de regra do banco que a aplicação não antecipou: nada foi gravado.
fn refused() -> AuthError {
    conflict(
        "composition_refused",
        "A operação não atende às conferências de composição neste momento, provavelmente porque outra pessoa alterou a composição, uma composição usada ou a edição do catálogo. Atualize a tela e confira antes de tentar de novo. Nada foi gravado.",
    )
}

fn money(value: ExactDecimal) -> String {
    let rounded = value.round_away(6).unwrap_or(value);
    format!(
        "R$ {}",
        format_decimal_pt_br(
            &rounded
                .fixed_text(6)
                .unwrap_or_else(|_| rounded.to_string())
        )
    )
}
fn pt(value: &str) -> String {
    format_decimal_pt_br(value)
}
/// Percentual sem zeros à direita: "20.000000" vira "20".
fn pct(value: &str) -> String {
    let trimmed = if value.contains('.') {
        value.trim_end_matches('0').trim_end_matches('.')
    } else {
        value
    };
    pt(trimmed)
}
/// Números com ponto decimal dentro de um texto de memória passam ao formato brasileiro.
/// Um ponto só faz parte do número quando há dígito depois dele (fim de frase não conta).
fn localize(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit()
                    || (chars[i] == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)))
            {
                i += 1;
            }
            let run: String = chars[start..i].iter().collect();
            if run.contains('.') {
                out.push_str(&pt(&run));
            } else {
                out.push_str(&run);
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}
fn pt_opt(value: &Option<String>) -> String {
    value.as_deref().map(pt).unwrap_or_default()
}

/// Número digitado no formato brasileiro, em texto canônico. Vazio é ausente.
fn number(text: &str, what: &str) -> Result<Option<String>, AuthError> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    parse_decimal_pt_br(text, DecimalKind::Quantity)
        .map(|p| Some(p.canonical))
        .map_err(|e| input(format!("{what}: {e}")))
}
fn required(text: &str, what: &str) -> Result<String, AuthError> {
    number(text, what)?.ok_or_else(|| input(format!("Informe {what}.")))
}
fn typed<T: FromStr<Err = canteiro_domain::decimal::DecimalError>>(
    text: &str,
    what: &str,
) -> Result<T, AuthError> {
    text.parse::<T>()
        .map_err(|e| rule(CompositionError::from(e)).with_prefix(what))
}

trait Prefix {
    fn with_prefix(self, what: &str) -> Self;
}
impl Prefix for AuthError {
    fn with_prefix(self, what: &str) -> Self {
        let message = format!("{what}: {}", self.message);
        AuthError::new(self.kind, self.code, message)
    }
}

fn line_text(value: &str, min: usize, max: usize, what: &str) -> Result<String, AuthError> {
    let value = value.trim();
    let n = value.chars().count();
    if n < min || n > max || value.chars().any(char::is_control) {
        return Err(input(format!(
            "Informe {what} com {min} a {max} caracteres, sem quebras de linha."
        )));
    }
    Ok(value.to_owned())
}

/// Pessoa, empresa e capacidades conferidas na transação.
struct Reach {
    tenant: Uuid,
    can: CatalogAbilities,
    administrator: bool,
}
impl Reach {
    fn sees_people(&self) -> bool {
        self.can.manage || self.can.review || self.administrator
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
    let administrator = own.role == "administrator" && actor.mfa;
    Ok(Reach {
        tenant,
        can: CatalogAbilities::resolve(&granted, own.role == "administrator", actor.mfa),
        administrator,
    })
}

/// O que a tela abriu.
#[derive(Clone, Debug, Default)]
pub struct CompositionQuery {
    pub composition: Option<String>,
    pub item_code: Option<String>,
}

fn check_query(q: &CompositionQuery) -> Result<(), AuthError> {
    if let Some(c) = &q.composition
        && Uuid::parse_str(c).is_err()
    {
        return Err(unavailable_composition());
    }
    if let Some(code) = &q.item_code
        && (code.is_empty() || code.len() > 40 || code.chars().any(char::is_control))
    {
        return Err(input("Informe um código de item com até 40 caracteres."));
    }
    Ok(())
}

// Dados carregados de uma vez e cálculo recursivo.

struct Book {
    sets: Vec<StoredParameterSet>,
    set_revisions: Vec<StoredParameterRevision>,
    compositions: BTreeMap<Uuid, StoredComposition>,
    revisions: BTreeMap<(Uuid, i32), StoredRevision>,
    components: BTreeMap<(Uuid, i32), Vec<StoredComponent>>,
    calculations: Vec<StoredCalculation>,
    editions: BTreeMap<Uuid, StoredEdition>,
    items: BTreeMap<Uuid, BTreeMap<String, StoredItem>>,
    conversions: BTreeMap<Uuid, Vec<StoredConversion>>,
    emails: BTreeMap<Uuid, String>,
}

impl Book {
    async fn load(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Self, AuthError> {
        let sets = tx.pricing_sets(tenant).await?;
        let set_revisions = tx.pricing_revisions(tenant).await?;
        let compositions = tx
            .compositions(tenant)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect();
        let revisions: BTreeMap<_, _> = tx
            .composition_revisions(tenant)
            .await?
            .into_iter()
            .map(|r| ((r.composition_id, r.revision), r))
            .collect();
        let mut components: BTreeMap<(Uuid, i32), Vec<StoredComponent>> = BTreeMap::new();
        for (c, r, k) in tx.composition_components(tenant).await? {
            components.entry((c, r)).or_default().push(k);
        }
        let calculations = tx.composition_calculations(tenant).await?;
        let editions: BTreeMap<Uuid, StoredEdition> = tx
            .catalog_editions(tenant)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect();
        let mut book = Self {
            sets,
            set_revisions,
            compositions,
            revisions,
            components,
            calculations,
            editions,
            items: BTreeMap::new(),
            conversions: BTreeMap::new(),
            emails: BTreeMap::new(),
        };
        // Revisão 017, M-3: e-mails pelos identificadores de quem preparou ou publicou,
        // sem limite de quantidade de membros.
        let people: Vec<Uuid> = book
            .revisions
            .values()
            .flat_map(|r| r.editors.iter().copied().chain(r.published_by))
            .chain(
                book.set_revisions
                    .iter()
                    .flat_map(|r| r.editors.iter().copied().chain(r.published_by)),
            )
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !people.is_empty() {
            book.emails = tx
                .pricing_people(tenant, &people)
                .await?
                .into_iter()
                .collect();
        }
        let used: BTreeSet<Uuid> = book
            .revisions
            .values()
            .map(|r| r.fields.edition_id)
            .collect();
        for edition in used {
            book.load_edition(tx, tenant, edition).await?;
        }
        Ok(book)
    }

    async fn load_edition(
        &mut self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        edition: Uuid,
    ) -> Result<(), AuthError> {
        if self.items.contains_key(&edition) {
            return Ok(());
        }
        let Some(e) = self.editions.get(&edition) else {
            return Ok(());
        };
        let catalog = e.catalog_id;
        let items = tx
            .catalog_edition_items(tenant, edition)
            .await?
            .into_iter()
            .map(|i| (i.code.clone(), i))
            .collect();
        self.items.insert(edition, items);
        let conversions = tx.catalog_conversions(tenant, catalog).await?;
        self.conversions.insert(edition, conversions);
        Ok(())
    }

    fn edition_label(&self, id: Uuid) -> String {
        self.editions
            .get(&id)
            .map(|e| {
                let competence = Competence::from_str(&e.competence)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|_| e.competence.clone());
                format!(
                    "{} {}, {}, revisão {}{}",
                    competence,
                    e.locality_label,
                    regime_label(&e.regime),
                    e.revision,
                    if e.withdrawn_at.is_some() {
                        " (retirada de novas escolhas)"
                    } else {
                        ""
                    }
                )
            })
            .unwrap_or_else(|| "Edição indisponível".into())
    }

    fn edition_usable(&self, id: Uuid) -> bool {
        self.editions
            .get(&id)
            .is_some_and(|e| e.status == "published" && e.withdrawn_at.is_none())
    }

    fn current_published(&self, composition: Uuid) -> Option<i32> {
        self.compositions
            .get(&composition)
            .and_then(|c| c.current_revision)
            .filter(|r| {
                self.revisions
                    .get(&(composition, *r))
                    .is_some_and(|x| x.status == "published")
            })
    }

    fn draft_of(&self, composition: Uuid) -> Option<&StoredRevision> {
        self.revisions
            .values()
            .find(|r| r.composition_id == composition && r.status == "draft")
    }

    /// Revisões publicadas vigentes de cada conjunto.
    fn published_sets(&self) -> Vec<(&StoredParameterSet, &StoredParameterRevision)> {
        self.sets
            .iter()
            .filter_map(|s| {
                let r = self
                    .set_revisions
                    .iter()
                    .find(|r| r.set_id == s.id && r.status == "published")?;
                Some((s, r))
            })
            .collect()
    }

    /// Grafo da empresa: rascunhos e publicadas vigentes de composições ativas.
    fn graph(&self) -> Graph<Uuid> {
        let mut g: Graph<Uuid> = BTreeMap::new();
        for c in self.compositions.values() {
            let mut children = vec![];
            for r in self.revisions.values().filter(|r| {
                r.composition_id == c.id && matches!(r.status.as_str(), "draft" | "published")
            }) {
                for k in self
                    .components
                    .get(&(c.id, r.revision))
                    .into_iter()
                    .flatten()
                {
                    if let Some(child) = k.child_id {
                        children.push(child);
                    }
                }
            }
            children.sort();
            children.dedup();
            g.insert(c.id, (c.code.clone(), children));
        }
        g
    }

    fn code(&self, id: Uuid) -> String {
        self.compositions
            .get(&id)
            .map(|c| c.code.clone())
            .unwrap_or_default()
    }

    fn email(&self, id: Uuid) -> String {
        self.emails
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "pessoa que não está mais na empresa".into())
    }
}

fn regime_label(value: &str) -> String {
    canteiro_domain::catalog::PayrollRegime::parse(value)
        .map(|r| r.label().to_lowercase())
        .unwrap_or_default()
}

fn parameters(f: &ParameterFields) -> Result<PriceParameters, CompositionError> {
    let pct = |v: &str| v.parse::<Percent>().map_err(CompositionError::from);
    let mode = |v: &str| ApplyMode::parse(v).unwrap_or(ApplyMode::Apply);
    Ok(PriceParameters {
        charges: f.charges_percent.as_deref().map(pct).transpose()?,
        charges_mode: mode(&f.charges_mode),
        bdi: pct(&f.bdi_percent)?,
        bdi_mode: mode(&f.bdi_mode),
        discount: pct(&f.discount_percent)?,
        equipment_interest: f
            .equipment_interest_percent
            .as_deref()
            .map(pct)
            .transpose()?,
        reference_salary: f
            .reference_salary
            .as_deref()
            .map(Money::from_str)
            .transpose()
            .map_err(CompositionError::from)?,
        hours_per_month: f
            .hours_per_month
            .as_deref()
            .map(Quantity::from_str)
            .transpose()
            .map_err(CompositionError::from)?,
    })
}

/// Erro de cálculo com o código da composição em que aconteceu.
#[derive(Debug)]
struct Failure {
    code: String,
    error: CompositionError,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Composição {}: {}", self.code, self.error)
    }
}

struct Calculator<'a> {
    book: &'a Book,
    params: &'a PriceParameters,
    memo: BTreeMap<(Uuid, i32), CostMemory>,
}

impl<'a> Calculator<'a> {
    fn new(book: &'a Book, params: &'a PriceParameters) -> Self {
        Self {
            book,
            params,
            memo: BTreeMap::new(),
        }
    }

    /// Custo de uma revisão com os componentes dados (gravados ou digitados).
    fn cost_with(
        &mut self,
        composition: Uuid,
        fields: &RevisionFields,
        components: &[StoredComponent],
        depth: usize,
    ) -> Result<CostMemory, Failure> {
        let code = self.book.code(composition);
        let fail = |error| Failure {
            code: code.clone(),
            error,
        };
        if depth > rules::MAX_DEPTH {
            return Err(fail(CompositionError::TooDeep));
        }
        let mode = if fields.cost_mode == "informed" {
            CostMode::Informed {
                cost: fields
                    .informed_cost
                    .as_deref()
                    .unwrap_or("0")
                    .parse::<UnitPrice>()
                    .map_err(|e| fail(e.into()))?,
                basis: fields
                    .informed_basis
                    .as_deref()
                    .and_then(PriceBasis::parse)
                    .unwrap_or(PriceBasis::DirectCost),
            }
        } else {
            CostMode::Formula
        };
        let productivity = fields
            .productivity
            .as_deref()
            .map(Quantity::from_str)
            .transpose()
            .map_err(|e| fail(e.into()))?;
        let mut lines = vec![];
        for k in components {
            lines.push(
                self.line(fields.edition_id, k, depth)
                    .map_err(|e| match e {
                        Ok(error) => fail(error),
                        Err(inner) => inner,
                    })?,
            );
        }
        rules::compute(
            &CompositionInput {
                mode,
                productivity,
                lines,
            },
            self.params,
        )
        .map_err(fail)
    }

    fn revision(
        &mut self,
        composition: Uuid,
        revision: i32,
        depth: usize,
    ) -> Result<CostMemory, Failure> {
        if let Some(m) = self.memo.get(&(composition, revision)) {
            return Ok(m.clone());
        }
        let book = self.book;
        let Some(r) = book.revisions.get(&(composition, revision)) else {
            return Err(Failure {
                code: book.code(composition),
                error: CompositionError::Empty,
            });
        };
        let components = book
            .components
            .get(&(composition, revision))
            .cloned()
            .unwrap_or_default();
        let memory = self.cost_with(composition, &r.fields, &components, depth)?;
        self.memo.insert((composition, revision), memory.clone());
        Ok(memory)
    }

    /// `Err(Ok(_))` é erro desta composição; `Err(Err(_))` vem de uma filha.
    #[allow(clippy::result_large_err)]
    fn line(
        &mut self,
        edition: Uuid,
        k: &StoredComponent,
        depth: usize,
    ) -> Result<Line, Result<CompositionError, Failure>> {
        let position = u32::try_from(k.position).unwrap_or(0);
        let category = ComponentCategory::parse(&k.category)
            .ok_or(Ok(CompositionError::CategoryMismatch { position }))?;
        let coef = |v: &Option<String>| -> Result<Coefficient, Result<CompositionError, Failure>> {
            v.as_deref()
                .unwrap_or("0")
                .parse::<Coefficient>()
                .map_err(|e| Ok(e.into()))
        };
        let qty = |v: &Option<String>| -> Result<Quantity, Result<CompositionError, Failure>> {
            v.as_deref()
                .unwrap_or("0")
                .parse::<Quantity>()
                .map_err(|e| Ok(e.into()))
        };
        let book = self.book;
        let item = |code: &Option<String>| {
            code.as_deref()
                .and_then(|c| book.items.get(&edition).and_then(|m| m.get(c)))
        };
        let price = |i: &StoredItem| {
            i.unit_price
                .as_deref()
                .and_then(|p| p.parse::<UnitPrice>().ok())
        };
        let missing = || Ok(CompositionError::MissingPrice { position });
        let (label, kind) = match k.kind.as_str() {
            "item" | "crew" | "transport" => {
                let i = item(&k.item_code).ok_or_else(missing)?;
                let label = format!("{} {}", i.code, i.description);
                let kind = match k.kind.as_str() {
                    "item" => {
                        let item_unit = MeasureUnit::from_str(&i.unit).map_err(|_| missing())?;
                        let line_unit = k
                            .line_unit
                            .as_deref()
                            .and_then(|u| MeasureUnit::from_str(u).ok())
                            .unwrap_or(item_unit);
                        let conversion = book.conversions.get(&edition).and_then(|list| {
                            list.iter()
                                .filter(|c| c.code == i.code)
                                .find(|c| {
                                    let pair = (c.from_unit.as_str(), c.to_unit.as_str());
                                    let (a, b) = (line_unit.symbol(), item_unit.symbol());
                                    pair == (a, b) || pair == (b, a)
                                })
                                .and_then(|c| {
                                    Some(Conversion {
                                        from: MeasureUnit::from_str(&c.from_unit).ok()?,
                                        to: MeasureUnit::from_str(&c.to_unit).ok()?,
                                        factor: c.factor.parse::<Factor>().ok()?,
                                    })
                                })
                        });
                        LineKind::Item {
                            coefficient: coef(&k.coefficient)?,
                            line_unit,
                            item_unit,
                            conversion,
                            price: price(i),
                            equipment_use: k.equipment_use.as_deref().and_then(EquipmentUse::parse),
                        }
                    }
                    "crew" => LineKind::Crew {
                        quantity: coef(&k.coefficient)?,
                        price: price(i),
                    },
                    _ => {
                        let distance = qty(&k.distance)?;
                        LineKind::Transport {
                            mass: qty(&k.mass)?,
                            distance: if k.distance_unit.as_deref() == Some("m") {
                                Distance::Metres {
                                    value: distance,
                                    confirmed: k.distance_confirmed,
                                }
                            } else {
                                Distance::Kilometres(distance)
                            },
                            price: price(i),
                        }
                    }
                };
                (label, kind)
            }
            "child" => {
                let child = k.child_id.ok_or_else(missing)?;
                let revision = k.child_revision.unwrap_or(0);
                let memory = self.revision(child, revision, depth + 1).map_err(Err)?;
                let code = book.code(child);
                (
                    format!("{code} (revisão {revision})"),
                    LineKind::Child {
                        coefficient: coef(&k.coefficient)?,
                        code,
                        direct_cost: memory.direct_cost,
                        basis: memory.basis,
                    },
                )
            }
            _ => {
                let mut bases: Vec<IncidenceBase> = k
                    .base_positions
                    .iter()
                    .filter_map(|p| u32::try_from(*p).ok())
                    .map(IncidenceBase::Position)
                    .collect();
                bases.extend(
                    k.base_categories
                        .iter()
                        .filter_map(|c| ComponentCategory::parse(c))
                        .map(IncidenceBase::Category),
                );
                (
                    "Incidência".into(),
                    LineKind::Incidence {
                        rate: k
                            .incidence_rate
                            .as_deref()
                            .unwrap_or("0")
                            .parse::<Percent>()
                            .map_err(|e| Ok(e.into()))?,
                        bases,
                    },
                )
            }
        };
        Ok(Line {
            position,
            label,
            category,
            kind,
        })
    }
}

fn price_of(
    memory: &CostMemory,
    params: &PriceParameters,
) -> Result<ServicePrice, CompositionError> {
    rules::price_service(memory.direct_cost, memory.basis, params)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct RecordedMemory {
    memory: CostMemory,
    price: ServicePrice,
}

fn groups(memory: &CostMemory) -> Vec<MemoryGroupView> {
    let mut out: Vec<MemoryGroupView> = vec![];
    for category in ComponentCategory::ALL {
        let lines: Vec<MemoryLineView> = memory
            .lines
            .iter()
            .filter(|l| l.category == *category)
            .map(|l| MemoryLineView {
                position: l.position,
                label: l.label.clone(),
                formula: localize(&l.formula),
                conversion: l.conversion.as_deref().map(localize),
                value_text: l.value.map(money).unwrap_or_else(|| "não somado".into()),
                counted: l.value.is_some(),
            })
            .collect();
        if lines.is_empty() {
            continue;
        }
        let subtotal = memory
            .categories
            .iter()
            .find(|c| c.category == *category)
            .map(|c| money(c.total))
            .unwrap_or_else(|| "não somado".into());
        out.push(MemoryGroupView {
            category: *category,
            label: category.label().into(),
            subtotal_text: subtotal,
            lines,
        });
    }
    out
}

fn price_view(
    set: &StoredParameterSet,
    set_rev: &StoredParameterRevision,
    memory: &CostMemory,
    price: &ServicePrice,
    recorded_text: Option<String>,
) -> PriceView {
    PriceView {
        set_id: set.id.to_string(),
        set_revision: set_rev.revision,
        set_label: set_label(set, set_rev),
        direct_cost: price.direct_cost.to_string(),
        direct_cost_text: money(price.direct_cost.value()),
        bdi_text: if price.bdi_applied {
            format!(
                "BDI {}%: {}",
                pct(&set_rev.fields.bdi_percent),
                money(price.bdi_amount)
            )
        } else if memory.basis == PriceBasis::SellingPrice {
            "BDI já incorporado no preço de venda informado".into()
        } else {
            "BDI já incorporado na fonte: não aplicado de novo".into()
        },
        discount_text: format!(
            "Desconto {}%: {}",
            pct(&set_rev.fields.discount_percent),
            money(price.discount_amount)
        ),
        unit_price: price.unit_price.to_string(),
        unit_price_text: money(price.unit_price.value()),
        free: price.free,
        note: localize(&price.note),
        recorded: recorded_text.is_some(),
        recorded_text: recorded_text.unwrap_or_else(|| {
            if set_rev.status == "draft" {
                "Prévia com o rascunho do conjunto; nada registrado.".into()
            } else {
                "Prévia calculada agora pelo servidor; não registrada.".into()
            }
        }),
        groups: groups(memory),
        problem: None,
    }
}

fn set_label(set: &StoredParameterSet, set_rev: &StoredParameterRevision) -> String {
    if set_rev.status == "draft" {
        format!("{} (rascunho da revisão {})", set.name, set_rev.revision)
    } else {
        format!("{} (revisão {})", set.name, set_rev.revision)
    }
}

fn local_time(at: chrono::DateTime<chrono::Utc>) -> String {
    at.with_timezone(&chrono_tz::America::Sao_Paulo)
        .format("%d/%m/%Y às %H:%M")
        .to_string()
}

/// Preço calculado agora, sem registro, de uma revisão sob uma revisão de conjunto.
fn computed(
    book: &Book,
    composition: Uuid,
    revision: i32,
    set: &StoredParameterSet,
    set_rev: &StoredParameterRevision,
) -> PriceView {
    let result = parameters(&set_rev.fields)
        .map_err(|e| e.to_string())
        .and_then(|p| {
            let m = Calculator::new(book, &p)
                .revision(composition, revision, 0)
                .map_err(|e| e.to_string())?;
            let price = price_of(&m, &p).map_err(|e| e.to_string())?;
            Ok((m, price))
        });
    match result {
        Ok((m, price)) => price_view(set, set_rev, &m, &price, None),
        Err(text) => PriceView {
            set_id: set.id.to_string(),
            set_revision: set_rev.revision,
            set_label: set_label(set, set_rev),
            direct_cost: String::new(),
            direct_cost_text: String::new(),
            bdi_text: String::new(),
            discount_text: String::new(),
            unit_price: String::new(),
            unit_price_text: String::new(),
            free: false,
            note: String::new(),
            recorded: false,
            recorded_text: String::new(),
            groups: vec![],
            problem: Some(text),
        },
    }
}

/// Cálculos registrados de uma revisão de composição, em ordem de conjunto e revisão.
fn recorded_prices(book: &Book, composition: Uuid, revision: i32) -> Vec<PriceView> {
    let mut out: Vec<(String, i32, PriceView)> = book
        .calculations
        .iter()
        .filter(|c| c.composition_id == composition && c.revision == revision)
        .filter_map(|c| {
            let set = book.sets.iter().find(|s| s.id == c.set_id)?;
            let set_rev = book
                .set_revisions
                .iter()
                .find(|r| r.set_id == c.set_id && r.revision == c.set_revision)?;
            let m = serde_json::from_str::<RecordedMemory>(&c.memory).ok()?;
            Some((
                set.name.clone(),
                c.set_revision,
                price_view(
                    set,
                    set_rev,
                    &m.memory,
                    &m.price,
                    Some(format!("Registrado em {}", local_time(c.created_at))),
                ),
            ))
        })
        .collect();
    out.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    out.into_iter().map(|(_, _, v)| v).collect()
}

fn status_label(status: &str) -> &'static str {
    match status {
        "draft" => "Rascunho",
        "published" => "Publicada",
        "superseded" => "Substituída",
        _ => "Situação desconhecida",
    }
}

fn apply_label(mode: &str) -> &'static str {
    ApplyMode::parse(mode).map(|m| m.label()).unwrap_or("")
}

fn parameter_lines(f: &ParameterFields) -> Vec<String> {
    let base = Competence::from_str(&f.base_month)
        .map(|c| c.to_string())
        .unwrap_or_else(|_| f.base_month.clone());
    let mut lines = vec![format!(
        "Tabela e data-base: {}, {}",
        f.reference_label, base
    )];
    if let Some(s) = &f.reference_salary {
        lines.push(format!("Salário de referência: R$ {}", pt(s)));
    }
    if let Some(h) = &f.hours_per_month {
        lines.push(format!("Horas por mês: {}", pt(h)));
    }
    if let (Some(s), Some(h)) = (&f.reference_salary, &f.hours_per_month)
        && let (Ok(s), Ok(h)) = (s.parse::<ExactDecimal>(), h.parse::<ExactDecimal>())
        && let Ok(v) = s.divide_rounded(h, 10)
    {
        lines.push(format!(
            "Custo horário de referência (salário ÷ horas, só exibido): {}",
            money(v)
        ));
    }
    lines.push(match &f.charges_percent {
        Some(c) => format!(
            "Encargos sobre mão de obra: {}% ({})",
            pct(c),
            apply_label(&f.charges_mode).to_lowercase()
        ),
        None => format!(
            "Encargos sobre mão de obra: {}",
            apply_label(&f.charges_mode).to_lowercase()
        ),
    });
    lines.push(format!(
        "BDI: {}% ({})",
        pct(&f.bdi_percent),
        apply_label(&f.bdi_mode).to_lowercase()
    ));
    lines.push(format!("Desconto: {}%", pct(&f.discount_percent)));
    if let Some(j) = &f.equipment_interest_percent {
        lines.push(format!(
            "Juros de equipamento: {}% (registrado; nenhuma fórmula de juros é aplicada)",
            pct(j)
        ));
    }
    lines
}

fn parameter_input(f: &ParameterFields) -> ParameterInput {
    ParameterInput {
        base_month: f.base_month.get(..7).unwrap_or_default().to_owned(),
        reference_label: f.reference_label.clone(),
        reference_salary: pt_opt(&f.reference_salary),
        hours_per_month: pt_opt(&f.hours_per_month),
        charges_percent: pt_opt(&f.charges_percent),
        charges_mode: ApplyMode::parse(&f.charges_mode),
        bdi_percent: pt(&f.bdi_percent),
        bdi_mode: ApplyMode::parse(&f.bdi_mode),
        discount_percent: pt(&f.discount_percent),
        equipment_interest_percent: pt_opt(&f.equipment_interest_percent),
    }
}

fn parameter_fields(i: &ParameterInput) -> Result<ParameterFields, AuthError> {
    let base = Competence::from_str(i.base_month.trim())
        .map_err(|_| input("Informe a data-base dos preços como mês e ano."))?;
    let f = ParameterFields {
        base_month: format!("{}-01", base.canonical()),
        reference_label: line_text(&i.reference_label, 2, 160, "a tabela de referência")?,
        reference_salary: number(&i.reference_salary, "Salário de referência")?,
        hours_per_month: number(&i.hours_per_month, "Horas por mês")?,
        charges_percent: number(&i.charges_percent, "Encargos")?,
        charges_mode: i
            .charges_mode
            .ok_or_else(|| {
                input("Escolha se os encargos são aplicados ou já estão incorporados na fonte.")
            })?
            .as_str()
            .into(),
        bdi_percent: required(&i.bdi_percent, "o BDI, mesmo que seja 0")?,
        bdi_mode: i
            .bdi_mode
            .ok_or_else(|| input("Escolha se o BDI é aplicado ou já está incorporado na fonte."))?
            .as_str()
            .into(),
        discount_percent: required(&i.discount_percent, "o desconto, mesmo que seja 0")?,
        equipment_interest_percent: number(&i.equipment_interest_percent, "Juros de equipamento")?,
    };
    if let Some(s) = &f.reference_salary {
        s.parse::<Money>()
            .map_err(|_| input("Salário de referência: use até 2 casas decimais."))?;
    }
    parameters(&f).and_then(|p| p.validate()).map_err(rule)?;
    Ok(f)
}

/// Rascunho digitado convertido em cabeçalho e componentes, com as filhas fixadas na
/// revisão publicada vigente.
fn draft_parts(
    book: &Book,
    composition: Uuid,
    d: &DraftInput,
) -> Result<(RevisionFields, Vec<StoredComponent>), AuthError> {
    let edition = Uuid::parse_str(&d.edition_id)
        .map_err(|_| input("Escolha uma edição disponível do catálogo."))?;
    if !book.edition_usable(edition) {
        return Err(input(
            "A edição escolhida não está disponível para novas escolhas. Escolha uma edição disponibilizada e não retirada.",
        ));
    }
    let mut fields = RevisionFields {
        edition_id: edition,
        cost_mode: if d.informed { "informed" } else { "formula" }.into(),
        productivity: number(&d.productivity, "Produtividade da equipe")?,
        ..RevisionFields::default()
    };
    if let Some(p) = &fields.productivity {
        let q: Quantity = typed(p, "Produtividade da equipe")?;
        if q.value().is_zero() {
            return Err(rule(CompositionError::MissingProductivity));
        }
    }
    if d.informed {
        let cost = required(&d.informed_cost, "o custo informado")?;
        let _: UnitPrice = typed(&cost, "Custo informado")?;
        fields.informed_cost = Some(cost);
        fields.informed_basis = Some(
            d.informed_basis
                .ok_or_else(|| {
                    input("Diga se o custo informado é custo direto ou preço de venda.")
                })?
                .as_str()
                .into(),
        );
        fields.informed_origin = Some(line_text(
            &d.informed_origin,
            5,
            300,
            "a origem do custo informado (fonte, cotação ou documento)",
        )?);
    }
    if d.components.len() > rules::MAX_LINES {
        return Err(rule(CompositionError::TooLarge));
    }
    let items = book.items.get(&edition);
    let mut out = vec![];
    for (index, c) in d.components.iter().enumerate() {
        let position = i32::try_from(index + 1).unwrap_or(i32::MAX);
        let at = format!("Componente {position}");
        let kind = c
            .kind
            .ok_or_else(|| input(format!("{at}: escolha o tipo.")))?;
        let mut k = StoredComponent {
            position,
            kind: kind.as_str().into(),
            ..StoredComponent::default()
        };
        match kind {
            ComponentKind::Item | ComponentKind::Crew | ComponentKind::Transport => {
                let code = c.item_code.trim();
                let item = items.and_then(|m| m.get(code)).ok_or_else(|| {
                    input(format!(
                        "{at}: o código {code} não existe na edição escolhida. Confira o código ou escolha outra edição."
                    ))
                })?;
                let category = match kind {
                    ComponentKind::Item => c.category.unwrap_or(
                        ComponentCategory::parse(&item.category)
                            .unwrap_or(ComponentCategory::Material),
                    ),
                    _ => ComponentCategory::parse(&item.category)
                        .unwrap_or(ComponentCategory::Service),
                };
                if !ComponentCategory::allowed_for_catalog(&item.category).contains(&category) {
                    return Err(input(format!(
                        "{at}: o item {code} é {} no catálogo e não pode entrar como {}.",
                        item.category_label(),
                        category.label().to_lowercase()
                    )));
                }
                k.category = category.as_str().into();
                k.item_code = Some(code.to_owned());
                match kind {
                    ComponentKind::Item => {
                        let unit = if c.line_unit.trim().is_empty() {
                            item.unit.clone()
                        } else {
                            MeasureUnit::from_str(c.line_unit.trim())
                                .map_err(|_| input(format!("{at}: unidade não reconhecida.")))?
                                .symbol()
                                .to_owned()
                        };
                        k.line_unit = Some(unit);
                        let coefficient = required(
                            &c.coefficient,
                            &format!("o coeficiente do componente {position}"),
                        )?;
                        let _: Coefficient = typed(&coefficient, &at)?;
                        k.coefficient = Some(coefficient);
                        if category == ComponentCategory::Equipment {
                            k.equipment_use = c.equipment_use.map(|u| u.as_str().into());
                        }
                    }
                    ComponentKind::Crew => {
                        if item.unit != "h"
                            || !matches!(
                                category,
                                ComponentCategory::Labor | ComponentCategory::Equipment
                            )
                        {
                            return Err(input(format!(
                                "{at}: integrante de equipe usa item de mão de obra ou equipamento com preço por hora."
                            )));
                        }
                        let q = required(
                            &c.coefficient,
                            &format!("a quantidade do componente {position}"),
                        )?;
                        let _: Coefficient = typed(&q, &at)?;
                        k.coefficient = Some(q);
                    }
                    _ => {
                        if item.unit != "t·km" {
                            return Err(input(format!(
                                "{at}: o transporte por fórmula usa item com preço por t·km."
                            )));
                        }
                        let mass = required(&c.mass, &format!("a massa do componente {position}"))?;
                        let distance = required(
                            &c.distance,
                            &format!("a distância do componente {position}"),
                        )?;
                        let _: Quantity = typed(&mass, &at)?;
                        let _: Quantity = typed(&distance, &at)?;
                        let unit = match c.distance_unit.trim() {
                            "km" | "" => "km",
                            "m" => "m",
                            _ => return Err(rule(CompositionError::DistanceUnit)),
                        };
                        if unit == "m" && !c.distance_confirmed {
                            return Err(input(format!(
                                "{at}: a distância está em metros. Confirme a conversão para quilômetros (1.000 m = 1 km) antes de salvar."
                            )));
                        }
                        k.mass = Some(mass);
                        k.distance = Some(distance);
                        k.distance_unit = Some(unit.into());
                        k.distance_confirmed = unit == "m" && c.distance_confirmed;
                    }
                }
            }
            ComponentKind::Child => {
                let code = c.child_code.trim().to_uppercase();
                let child = book
                    .compositions
                    .values()
                    .find(|x| x.code.to_uppercase() == code)
                    .ok_or_else(|| {
                        input(format!("{at}: não há composição {code} nesta empresa."))
                    })?;
                if child.id == composition {
                    return Err(rule(CompositionError::Cycle {
                        path: vec![child.code.clone(), child.code.clone()],
                    }));
                }
                if child.status != "active" {
                    return Err(input(format!(
                        "{at}: a composição {} está arquivada e não compõe outra.",
                        child.code
                    )));
                }
                let revision = book.current_published(child.id).ok_or_else(|| {
                    input(format!(
                        "{at}: a composição {} ainda não foi publicada e não pode compor outra. Publique-a antes.",
                        child.code
                    ))
                })?;
                // Revisão 017, M-8: a filha entra na categoria do seu tipo (Serviço ou
                // Transporte), qualquer que seja a enviada; o banco confere o mesmo.
                k.category = ComponentCategory::parse(&child.kind)
                    .unwrap_or(ComponentCategory::Service)
                    .as_str()
                    .into();
                let coefficient = required(
                    &c.coefficient,
                    &format!("o coeficiente do componente {position}"),
                )?;
                let _: Coefficient = typed(&coefficient, &at)?;
                k.coefficient = Some(coefficient);
                k.child_id = Some(child.id);
                k.child_revision = Some(revision);
            }
            ComponentKind::Incidence => {
                k.category = "incidence".into();
                let rate = required(
                    &c.rate,
                    &format!("a taxa da incidência do componente {position}"),
                )?;
                let _: Percent = typed(&rate, &at)?;
                k.incidence_rate = Some(rate);
                k.base_positions = c
                    .base_positions
                    .iter()
                    .filter_map(|p| i32::try_from(*p).ok())
                    .collect();
                k.base_categories = c
                    .base_categories
                    .iter()
                    .map(|x| x.as_str().into())
                    .collect();
            }
        }
        out.push(k);
    }
    Ok((fields, out))
}

trait CategoryLabel {
    fn category_label(&self) -> &'static str;
}
impl CategoryLabel for StoredItem {
    fn category_label(&self) -> &'static str {
        canteiro_domain::catalog::CatalogCategory::parse(&self.category)
            .map(|c| c.label())
            .unwrap_or("outra categoria")
    }
}

fn draft_input(book: &Book, r: &StoredRevision, components: &[StoredComponent]) -> DraftInput {
    DraftInput {
        edition_id: r.fields.edition_id.to_string(),
        informed: r.fields.cost_mode == "informed",
        informed_cost: pt_opt(&r.fields.informed_cost),
        informed_basis: r
            .fields
            .informed_basis
            .as_deref()
            .and_then(PriceBasis::parse),
        informed_origin: r.fields.informed_origin.clone().unwrap_or_default(),
        productivity: pt_opt(&r.fields.productivity),
        components: components
            .iter()
            .map(|k| ComponentInput {
                kind: ComponentKind::parse(&k.kind),
                category: ComponentCategory::parse(&k.category),
                item_code: k.item_code.clone().unwrap_or_default(),
                line_unit: k.line_unit.clone().unwrap_or_default(),
                coefficient: pt_opt(&k.coefficient),
                equipment_use: k.equipment_use.as_deref().and_then(EquipmentUse::parse),
                child_code: k.child_id.map(|c| book.code(c)).unwrap_or_default(),
                mass: pt_opt(&k.mass),
                distance: pt_opt(&k.distance),
                distance_unit: k.distance_unit.clone().unwrap_or_default(),
                distance_confirmed: k.distance_confirmed,
                rate: pt_opt(&k.incidence_rate),
                base_positions: k
                    .base_positions
                    .iter()
                    .filter_map(|p| u32::try_from(*p).ok())
                    .collect(),
                base_categories: k
                    .base_categories
                    .iter()
                    .filter_map(|c| ComponentCategory::parse(c))
                    .collect(),
            })
            .collect(),
    }
}

/// Parâmetros neutros para conferir a estrutura de um rascunho sem conjunto publicado.
fn neutral() -> PriceParameters {
    let zero = Percent::new(ExactDecimal::ZERO).expect("zero é percentual válido");
    PriceParameters {
        charges: None,
        charges_mode: ApplyMode::Incorporated,
        bdi: zero,
        bdi_mode: ApplyMode::Incorporated,
        discount: zero,
        equipment_interest: None,
        reference_salary: None,
        hours_per_month: None,
    }
}

fn revision_view(book: &Book, reach: &Reach, actor: Uuid, r: &StoredRevision) -> RevisionView {
    let components = book
        .components
        .get(&(r.composition_id, r.revision))
        .cloned()
        .unwrap_or_default();
    let mut prices = vec![];
    let mut problem = None;
    let structural = Calculator::new(book, &neutral()).revision(r.composition_id, r.revision, 0);
    if let Err(e) = &structural {
        problem = Some(e.to_string());
    }
    // Revisão 017, I-5: todos os cálculos registrados desta revisão, com a revisão do
    // conjunto usada; prévia só para conjunto publicado sem registro.
    prices.extend(recorded_prices(book, r.composition_id, r.revision));
    for (set, set_rev) in book.published_sets() {
        if prices.iter().any(|p| {
            p.recorded && p.set_id == set.id.to_string() && p.set_revision == set_rev.revision
        }) {
            continue;
        }
        prices.push(computed(book, r.composition_id, r.revision, set, set_rev));
    }
    let informed_text = (r.fields.cost_mode == "informed").then(|| {
        format!(
            "Valor informado: {} como {}. Origem: {}. Os componentes abaixo são apoio e não entram no custo.",
            r.fields
                .informed_cost
                .as_deref()
                .and_then(|v| v.parse::<ExactDecimal>().ok())
                .map(money)
                .unwrap_or_default(),
            r.fields
                .informed_basis
                .as_deref()
                .and_then(PriceBasis::parse)
                .map(|b| b.label().to_lowercase())
                .unwrap_or_default(),
            r.fields.informed_origin.clone().unwrap_or_default()
        )
    });
    let author_text = if reach.sees_people() {
        let editors: Vec<String> = r.editors.iter().map(|e| book.email(*e)).collect();
        let mut text = format!("Preparada por {}", editors.join(", "));
        if let (Some(by), Some(at)) = (r.published_by, r.published_at) {
            text.push_str(&format!(
                ". Publicada por {} em {}",
                book.email(by),
                at.with_timezone(&chrono_tz::America::Sao_Paulo)
                    .format("%d/%m/%Y às %H:%M")
            ));
        }
        text
    } else {
        match r.published_at {
            Some(at) => format!(
                "Publicada em {}",
                at.with_timezone(&chrono_tz::America::Sao_Paulo)
                    .format("%d/%m/%Y")
            ),
            None => "Em preparação".into(),
        }
    };
    let publish_block = (r.status == "draft").then(|| {
        if !reach.can.review {
            Some("Só quem tem Revisar e disponibilizar edições publica.".to_owned())
        } else if r.editors.contains(&actor) {
            Some("Você editou este rascunho; outra pessoa com a permissão de revisão publica.".to_owned())
        } else if !book.edition_usable(r.fields.edition_id) {
            Some("A edição do catálogo foi retirada de novas escolhas; escolha outra no rascunho.".to_owned())
        } else {
            problem.clone()
        }
    }).flatten();
    RevisionView {
        revision: r.revision,
        status: r.status.clone(),
        status_label: status_label(&r.status).into(),
        version: r.version,
        edition_label: book.edition_label(r.fields.edition_id),
        informed: r.fields.cost_mode == "informed",
        informed_text,
        productivity_text: r
            .fields
            .productivity
            .as_ref()
            .map(|p| format!("Produtividade da equipe: {} por hora", pt(p))),
        author_text,
        publish_block,
        draft: draft_input(book, r, &components),
        prices,
        problem,
    }
}

/// Preço de uma revisão de composição sob uma revisão de conjunto: o registrado, quando
/// houver, senão o calculado agora.
fn price_under(
    book: &Book,
    composition: Uuid,
    revision: i32,
    set_rev: &StoredParameterRevision,
) -> Option<ServicePrice> {
    if let Some(c) = book.calculations.iter().find(|c| {
        c.composition_id == composition
            && c.revision == revision
            && c.set_id == set_rev.set_id
            && c.set_revision == set_rev.revision
    }) {
        return serde_json::from_str::<RecordedMemory>(&c.memory)
            .ok()
            .map(|m| m.price);
    }
    let p = parameters(&set_rev.fields).ok()?;
    let m = Calculator::new(book, &p)
        .revision(composition, revision, 0)
        .ok()?;
    price_of(&m, &p).ok()
}

fn diff_lines(a: &ServicePrice, b: &ServicePrice) -> Option<Vec<DiffLineView>> {
    Some(
        rules::price_diff(a, b)
            .ok()?
            .into_iter()
            .map(|d| DiffLineView {
                field: d.field,
                before: money(d.before),
                after: money(d.after),
                difference: money(d.difference),
            })
            .collect(),
    )
}

/// Comparações de preço da revisão publicada (ORC18).
fn comparisons(book: &Book, id: Uuid, revision: i32) -> Vec<ComparisonView> {
    let mut out = vec![];
    let published = book.published_sets();
    let priced: Vec<_> = published
        .iter()
        .filter_map(|(s, r)| Some((*s, *r, price_under(book, id, revision, r)?)))
        .collect();
    if let (Some(a), Some(b)) = (priced.first(), priced.get(1))
        && let Some(lines) = diff_lines(&a.2, &b.2)
    {
        out.push(ComparisonView {
            title: format!("De {} para {}", set_label(a.0, a.1), set_label(b.0, b.1)),
            note: "Os dois primeiros conjuntos publicados, para a revisão publicada.".into(),
            draft: false,
            lines,
        });
    }
    // Revisão 017, I-4: rascunho de conjunto contra a revisão publicada do mesmo conjunto.
    for (set, published_rev) in published {
        let Some(draft) = book
            .set_revisions
            .iter()
            .find(|r| r.set_id == set.id && r.status == "draft")
        else {
            continue;
        };
        let before = price_under(book, id, revision, published_rev);
        let after = price_under(book, id, revision, draft);
        if let (Some(before), Some(after)) = (before, after)
            && let Some(lines) = diff_lines(&before, &after)
        {
            out.push(ComparisonView {
                title: format!(
                    "{}: revisão {} publicada e rascunho da revisão {}",
                    set.name, published_rev.revision, draft.revision
                ),
                note: "Prévia com o rascunho do conjunto: nada foi registrado. O preço muda só quando outra pessoa publicar o rascunho.".into(),
                draft: true,
                lines,
            });
        }
    }
    out
}

/// Efeito de um rascunho de conjunto no PU das revisões publicadas vigentes (ORC18).
fn effects(
    book: &Book,
    set: &StoredParameterSet,
    draft: &StoredParameterRevision,
) -> Vec<EffectView> {
    let published = book
        .set_revisions
        .iter()
        .find(|r| r.set_id == set.id && r.status == "published");
    book.compositions
        .values()
        .filter(|c| c.status == "active")
        .filter_map(|c| {
            let revision = book.current_published(c.id)?;
            let after = price_under(book, c.id, revision, draft);
            let before = published.and_then(|p| price_under(book, c.id, revision, p));
            let text = |p: &Option<ServicePrice>| {
                p.as_ref()
                    .map(|p| money(p.unit_price.value()))
                    .unwrap_or_else(|| "Sem preço calculável".into())
            };
            let difference = match (&before, &after) {
                (Some(b), Some(a)) => a
                    .unit_price
                    .value()
                    .checked_sub(b.unit_price.value())
                    .map(money)
                    .unwrap_or_default(),
                _ => String::new(),
            };
            Some(EffectView {
                composition_id: c.id.to_string(),
                code: c.code.clone(),
                before: if published.is_none() {
                    "Sem revisão publicada".into()
                } else {
                    text(&before)
                },
                after: text(&after),
                difference,
            })
        })
        .collect()
}

fn uses_of(book: &Book, id: Uuid) -> Vec<UseView> {
    let graph = book.graph();
    rules::dependents(&graph, id)
        .into_iter()
        .map(|d| {
            let direct: Vec<String> = book
                .revisions
                .values()
                .filter(|r| {
                    r.composition_id == d && matches!(r.status.as_str(), "draft" | "published")
                })
                .filter(|r| {
                    book.components
                        .get(&(d, r.revision))
                        .is_some_and(|ks| ks.iter().any(|k| k.child_id == Some(id)))
                })
                .map(|r| {
                    format!(
                        "revisão {} ({})",
                        r.revision,
                        status_label(&r.status).to_lowercase()
                    )
                })
                .collect();
            UseView {
                composition_id: d.to_string(),
                direct: !direct.is_empty(),
                text: if direct.is_empty() {
                    format!("{}: usa por meio de outra composição", book.code(d))
                } else {
                    format!("{}: {}", book.code(d), direct.join(", "))
                },
            }
        })
        .collect()
}

async fn compositions_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &CompositionQuery,
) -> Result<CompositionsState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = CompositionsState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        permissions: CompositionPermissions::default(),
        policy: rules::PRICING_POLICY.into(),
        parameter_sets: vec![],
        compositions: vec![],
        composition: None,
        editions: vec![],
        items: vec![],
        item_uses: None,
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
    state.organization = Some(CompositionOrganization {
        id: org.tenant_id.to_string(),
        name: org.name.clone(),
    });
    let reach = reach(tx, actor, tenant, &own).await?;
    state.permissions = CompositionPermissions {
        view: reach.can.view,
        manage: reach.can.manage,
        review: reach.can.review,
    };
    if !reach.can.view {
        if query.composition.is_some() || query.item_code.is_some() {
            return Err(unavailable_composition());
        }
        return Ok(state);
    }
    let book = Book::load(tx, tenant).await?;
    state.editions = book
        .editions
        .values()
        .filter(|e| e.status == "published" && e.withdrawn_at.is_none())
        .map(|e| EditionOption {
            id: e.id.to_string(),
            label: book.edition_label(e.id),
        })
        .collect();
    state.parameter_sets = book
        .sets
        .iter()
        .map(|s| {
            let revisions: Vec<ParameterRevisionView> = book
                .set_revisions
                .iter()
                .filter(|r| r.set_id == s.id)
                .map(|r| ParameterRevisionView {
                    revision: r.revision,
                    status: r.status.clone(),
                    status_label: status_label(&r.status).into(),
                    version: r.version,
                    input: parameter_input(&r.fields),
                    lines: parameter_lines(&r.fields),
                    author_text: if reach.sees_people() {
                        let mut t = format!(
                            "Preparada por {}",
                            r.editors.iter().map(|e| book.email(*e)).collect::<Vec<_>>().join(", ")
                        );
                        if let Some(by) = r.published_by {
                            t.push_str(&format!(". Publicada por {}", book.email(by)));
                        }
                        t
                    } else {
                        status_label(&r.status).into()
                    },
                    publish_block: (r.status == "draft")
                        .then(|| {
                            if !reach.can.review {
                                Some("Só quem tem Revisar e disponibilizar edições publica.".to_owned())
                            } else if r.editors.contains(&actor.id) {
                                Some("Você editou este rascunho; outra pessoa com a permissão de revisão publica.".to_owned())
                            } else {
                                None
                            }
                        })
                        .flatten(),
                    effects: if r.status == "draft" {
                        effects(&book, s, r)
                    } else {
                        vec![]
                    },
                })
                .collect();
            ParameterSetView {
                id: s.id.to_string(),
                name: s.name.clone(),
                version: s.version,
                current_label: s
                    .current_revision
                    .map(|r| format!("Revisão publicada: {r}"))
                    .unwrap_or_else(|| "Nenhuma revisão publicada".into()),
                revisions,
            }
        })
        .collect();
    state.compositions = book
        .compositions
        .values()
        .map(|c| {
            let current = book.current_published(c.id);
            let draft = book.draft_of(c.id);
            let shown = current
                .and_then(|r| book.revisions.get(&(c.id, r)))
                .or(draft);
            CompositionSummary {
                id: c.id.to_string(),
                code: c.code.clone(),
                description: c.description.clone(),
                unit: c.unit.clone(),
                kind_label: CompositionKind::parse(&c.kind)
                    .map(|k| k.label())
                    .unwrap_or("")
                    .into(),
                status_label: if c.status == "archived" {
                    "Arquivada".into()
                } else {
                    "Ativa".into()
                },
                revision_text: match (current, draft) {
                    (Some(r), Some(d)) => format!("Revisão {r} publicada; rascunho {}", d.revision),
                    (Some(r), None) => format!("Revisão {r} publicada"),
                    (None, Some(d)) => format!("Rascunho {}, nunca publicada", d.revision),
                    (None, None) => "Sem revisão".into(),
                },
                mode_text: shown
                    .map(|r| {
                        if r.fields.cost_mode == "informed" {
                            "Custo informado".into()
                        } else {
                            "Calculada pelos componentes".into()
                        }
                    })
                    .unwrap_or_default(),
            }
        })
        .collect();
    if let Some(code) = &query.item_code {
        let uses = tx.composition_item_uses(tenant, code).await?;
        state.item_uses = Some((
            code.clone(),
            uses.into_iter()
                .map(|u| UseView {
                    composition_id: u.composition_id.to_string(),
                    direct: true,
                    text: format!(
                        "{}: revisão {} ({})",
                        u.code,
                        u.revision,
                        status_label(&u.status).to_lowercase()
                    ),
                })
                .collect(),
        ));
    }
    if let Some(id) = &query.composition {
        let id = Uuid::parse_str(id).map_err(|_| unavailable_composition())?;
        let c = book
            .compositions
            .get(&id)
            .ok_or_else(unavailable_composition)?;
        let revisions: Vec<RevisionView> = book
            .revisions
            .values()
            .filter(|r| r.composition_id == id)
            .rev()
            .map(|r| revision_view(&book, &reach, actor.id, r))
            .collect();
        if let Some(d) = book.draft_of(id)
            && let Some(items) = book.items.get(&d.fields.edition_id)
        {
            state.items = items
                .values()
                .map(|i| ItemOption {
                    code: i.code.clone(),
                    label: format!(
                        "{} {} ({}, {})",
                        i.code,
                        i.description,
                        i.unit,
                        i.unit_price
                            .as_deref()
                            .map(|p| format!("R$ {}", pt(p)))
                            .unwrap_or_else(|| "sem preço".into())
                    ),
                    category: i.category.clone(),
                    unit: i.unit.clone(),
                })
                .collect();
        }
        let comparisons = book
            .current_published(id)
            .map(|r| comparisons(&book, id, r))
            .unwrap_or_default();
        state.composition = Some(CompositionDetail {
            id: c.id.to_string(),
            code: c.code.clone(),
            description: c.description.clone(),
            unit: c.unit.clone(),
            kind_label: CompositionKind::parse(&c.kind)
                .map(|k| k.label())
                .unwrap_or("")
                .into(),
            status: c.status.clone(),
            status_label: if c.status == "archived" {
                "Arquivada".into()
            } else {
                "Ativa".into()
            },
            version: c.version,
            archived_reason: c.archived_reason.clone(),
            revisions,
            dependents: uses_of(&book, id),
            comparisons,
        });
    }
    Ok(state)
}

fn act(command: &CompositionCommand) -> &'static str {
    match command {
        CompositionCommand::CreateParameterSet { .. } => "pricing_set_create",
        CompositionCommand::SaveParameterDraft { .. } => "pricing_set_save",
        CompositionCommand::DeriveParameterRevision { .. } => "pricing_set_derive",
        CompositionCommand::PublishParameterRevision { .. } => "pricing_set_publish",
        CompositionCommand::CreateComposition { .. } => "composition_create",
        CompositionCommand::SaveDraft { .. } => "composition_save",
        CompositionCommand::DeriveRevision { .. } => "composition_derive",
        CompositionCommand::PublishRevision { .. } => "composition_publish",
        CompositionCommand::Archive { .. } => "composition_archive",
    }
}

fn allowed(command: &CompositionCommand, reach: &Reach) -> Result<(), AuthError> {
    match command {
        CompositionCommand::PublishParameterRevision { .. }
        | CompositionCommand::PublishRevision { .. } => {
            if reach.can.review {
                Ok(())
            } else {
                Err(review_denied())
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

/// Prefixo do hash das entradas (decisão 0015, P25). A versão 3 (revisão 018 da correção
/// 017, M1) troca as frases da memória por campos estruturados por linha.
const HASH_PREFIX: &[u8] = b"canteiro-composition-v3\n";

/// Hash das entradas do cálculo: SHA-256 do prefixo seguido do JSON canônico (chaves em
/// ordem alfabética, sem espaços) da revisão, dos componentes gravados, dos parâmetros
/// completos do conjunto e de cada linha com as entradas usadas (código, coeficiente,
/// preço, conversão, revisão e custo direto da filha). Resultados (valor da linha, custo
/// direto, PU) e textos de apresentação não entram no hash.
fn input_hash(value: &serde_json::Value) -> Vec<u8> {
    let mut digest = Sha256::new();
    digest.update(HASH_PREFIX);
    digest.update(value.to_string().as_bytes());
    digest.finalize().to_vec()
}

/// Campos estruturados de uma linha para o hash (P25, versão 3).
fn hash_line(k: &StoredComponent, line: &Line) -> serde_json::Value {
    use serde_json::json;
    // Decimal canônico: sem zeros à direita ("2", "0.002", "100").
    let text = |d: ExactDecimal| d.as_decimal().normalize().to_string();
    let mut out = json!({
        "position": line.position,
        "category": line.category.as_str(),
        "kind": k.kind,
    });
    let fields = match &line.kind {
        LineKind::Item {
            coefficient,
            line_unit,
            item_unit,
            conversion,
            price,
            equipment_use,
        } => json!({
            "code": k.item_code,
            "coefficient": text(coefficient.value()),
            "line_unit": line_unit.symbol(),
            "item_unit": item_unit.symbol(),
            "price": price.map(|p| text(p.value())),
            "conversion": conversion.map(|c| json!({
                "from": c.from.symbol(), "to": c.to.symbol(), "factor": text(c.factor.value()),
            })),
            "equipment_use": equipment_use.map(EquipmentUse::as_str),
        }),
        LineKind::Crew { quantity, price } => json!({
            "code": k.item_code,
            "quantity": text(quantity.value()),
            "price": price.map(|p| text(p.value())),
        }),
        LineKind::Child {
            coefficient,
            code,
            direct_cost,
            basis,
        } => json!({
            "code": code,
            "child_revision": k.child_revision,
            "coefficient": text(coefficient.value()),
            "child_direct_cost": text(direct_cost.value()),
            "child_basis": basis.as_str(),
        }),
        LineKind::Transport {
            mass,
            distance,
            price,
        } => {
            let (distance, unit) = match distance {
                Distance::Kilometres(v) => (text(v.value()), "km"),
                Distance::Metres { value, .. } => (text(value.value()), "m"),
            };
            json!({
                "code": k.item_code,
                "mass": text(mass.value()),
                "distance": distance,
                "distance_unit": unit,
                "price": price.map(|p| text(p.value())),
            })
        }
        LineKind::Incidence { rate, bases } => json!({
            "rate": text(rate.value()),
            "bases": serde_json::to_value(bases).unwrap_or_default(),
        }),
    };
    if let (Some(target), serde_json::Value::Object(extra)) = (out.as_object_mut(), fields) {
        target.extend(extra);
    }
    out
}

fn hash_inputs(
    calc: &mut Calculator<'_>,
    composition: Uuid,
    revision: i32,
    set: &StoredParameterRevision,
) -> serde_json::Value {
    use serde_json::json;
    let book = calc.book;
    let r = book.revisions.get(&(composition, revision));
    let stored = book
        .components
        .get(&(composition, revision))
        .cloned()
        .unwrap_or_default();
    let components: Vec<serde_json::Value> = stored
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
    let lines: Vec<serde_json::Value> = match r {
        Some(r) if r.fields.cost_mode != "informed" => stored
            .iter()
            .filter_map(|k| {
                let line = calc.line(r.fields.edition_id, k, 0).ok()?;
                Some(hash_line(k, &line))
            })
            .collect(),
        _ => vec![],
    };
    let f = &set.fields;
    json!({
        "policy": rules::PRICING_POLICY,
        "composition": composition, "revision": revision,
        "edition": r.map(|r| r.fields.edition_id),
        "cost_mode": r.map(|r| r.fields.cost_mode.clone()),
        "informed_cost": r.and_then(|r| r.fields.informed_cost.clone()),
        "informed_basis": r.and_then(|r| r.fields.informed_basis.clone()),
        "productivity": r.and_then(|r| r.fields.productivity.clone()),
        "components": components,
        "set": set.set_id, "set_revision": set.revision,
        "parameters": {
            "base_month": f.base_month, "reference_label": f.reference_label,
            "reference_salary": f.reference_salary, "hours_per_month": f.hours_per_month,
            "charges_percent": f.charges_percent, "charges_mode": f.charges_mode,
            "bdi_percent": f.bdi_percent, "bdi_mode": f.bdi_mode,
            "discount_percent": f.discount_percent,
            "equipment_interest_percent": f.equipment_interest_percent,
        },
        "lines": lines,
    })
}

/// Registra o cálculo de uma revisão publicada sob uma revisão publicada de conjunto.
async fn record_calculation(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    book: &Book,
    composition: Uuid,
    revision: i32,
    set: &StoredParameterRevision,
    actor: Uuid,
) -> Result<Result<String, String>, AuthError> {
    let params = match parameters(&set.fields) {
        Ok(p) => p,
        Err(e) => return Ok(Err(e.to_string())),
    };
    let mut calc = Calculator::new(book, &params);
    let memory = match calc.revision(composition, revision, 0) {
        Ok(m) => m,
        Err(e) => return Ok(Err(e.to_string())),
    };
    let price = match price_of(&memory, &params) {
        Ok(p) => p,
        Err(e) => return Ok(Err(format!("Composição {}: {e}", book.code(composition)))),
    };
    let hash = input_hash(&hash_inputs(&mut calc, composition, revision, set));
    let recorded = RecordedMemory { memory, price };
    let text = serde_json::to_string(&recorded).map_err(|_| AuthError::unavailable())?;
    let stored = StoredCalculation {
        composition_id: composition,
        revision,
        set_id: set.set_id,
        set_revision: set.revision,
        basis: recorded.memory.basis.as_str().into(),
        direct_cost: recorded.price.direct_cost.to_string(),
        unit_price: recorded.price.unit_price.to_string(),
        free: recorded.price.free,
        memory: text,
        created_at: chrono::Utc::now(),
    };
    match tx
        .composition_calculation_insert(tenant, &stored, &hash, actor)
        .await?
    {
        Saved::Done => Ok(Ok(recorded.price.unit_price.to_string())),
        // Revisão 017, I-2: cálculo já existente não é tratado como gravado agora.
        Saved::Stale => Err(version_conflict()),
        _ => Err(refused()),
    }
}

impl AuthService {
    pub async fn compositions_context(
        &self,
        token: &str,
        query: &CompositionQuery,
    ) -> Result<CompositionsResponse, AuthError> {
        self.limit("compositions-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = compositions_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(CompositionsResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn compositions_execute(
        &self,
        token: &str,
        command: CompositionCommand,
        operation_key: Option<Uuid>,
        query: &CompositionQuery,
    ) -> Result<CompositionsResponse, AuthError> {
        self.limit("compositions-command", token, 60, 60).await?;
        check_query(query)?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
            return Err(context_changed());
        }
        membership_before_lock(&mut tx, &actor, tenant).await?;
        if !tx.org_lock_shared(tenant).await? {
            return Err(denied());
        }
        let own = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        // Permissões lidas com a trava compartilhada da empresa: retirada concorrente
        // espera este ato ou prevalece sobre ele.
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        allowed(&command, &reach)?;
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            let state = compositions_state(&mut tx, &actor, query).await?;
            tx.commit().await?;
            return Ok(CompositionsResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
            });
        }
        let (message, subject) = compositions_apply(&mut tx, &actor, &reach, &command).await?;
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
            Some("composition"),
            subject,
        )
        .await?;
        let state = compositions_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(CompositionsResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }
}

fn done(saved: Saved) -> Result<(), AuthError> {
    match saved {
        Saved::Done => Ok(()),
        Saved::Stale => Err(version_conflict()),
        Saved::Duplicate => Err(conflict(
            "composition_duplicate",
            "Já existe um registro com este código ou nome na empresa. Use outro ou abra o existente. Nada foi gravado.",
        )),
        Saved::Refused => Err(refused()),
    }
}

async fn compositions_apply(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    command: &CompositionCommand,
) -> Result<(String, Option<Uuid>), AuthError> {
    let tenant = reach.tenant;
    let audit = |action: &'static str, entity: &'static str, subject: Uuid| {
        AuditDraft::new(action, entity, Some(subject)).after("politica", rules::PRICING_POLICY)
    };
    match command {
        CompositionCommand::CreateParameterSet {
            name,
            parameters: p,
            ..
        } => {
            let name = line_text(name, 2, 120, "o nome do conjunto")?;
            let f = parameter_fields(p)?;
            let new = Uuid::new_v4();
            done(tx.pricing_set_insert(tenant, new, &name, actor.id).await?)?;
            done(
                tx.pricing_revision_insert(tenant, new, 1, &f, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("pricing_set_created", "pricing_parameter_set", new)
                    .versions(None, 1)
                    .after("nome", name.as_str())
                    .after("bdi", f.bdi_percent.as_str())
                    .after("desconto", f.discount_percent.as_str()),
            )
            .await?;
            Ok((
                format!(
                    "Conjunto {name} criado em rascunho. Outra pessoa com a permissão de revisão publica a revisão 1."
                ),
                Some(new),
            ))
        }
        CompositionCommand::SaveParameterDraft {
            set_id,
            revision,
            expected_version,
            parameters: p,
            ..
        } => {
            let set = id(set_id)?;
            tx.pricing_set_lock(tenant, set)
                .await?
                .ok_or_else(unavailable_composition)?;
            let f = parameter_fields(p)?;
            done(
                tx.pricing_revision_update(tenant, set, *revision, *expected_version, &f, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("pricing_set_saved", "pricing_parameter_set", set)
                    .versions(Some(*expected_version), expected_version + 1)
                    .after("revisao", *revision)
                    .after("bdi", f.bdi_percent.as_str())
                    .after("desconto", f.discount_percent.as_str())
                    .after(
                        "encargos",
                        f.charges_percent.clone().unwrap_or_default().as_str(),
                    ),
            )
            .await?;
            Ok((format!("Rascunho da revisão {revision} salvo."), Some(set)))
        }
        CompositionCommand::DeriveParameterRevision {
            set_id,
            expected_version,
            ..
        } => {
            let set = id(set_id)?;
            let s = tx
                .pricing_set_lock(tenant, set)
                .await?
                .ok_or_else(unavailable_composition)?;
            if s.version != *expected_version {
                return Err(version_conflict());
            }
            let revisions: Vec<StoredParameterRevision> = tx
                .pricing_revisions(tenant)
                .await?
                .into_iter()
                .filter(|r| r.set_id == set)
                .collect();
            if revisions.iter().any(|r| r.status == "draft") {
                return Err(conflict(
                    "composition_state",
                    "Este conjunto já tem um rascunho. Edite o rascunho existente. Nada foi gravado.",
                ));
            }
            let current = revisions
                .iter()
                .find(|r| r.status == "published")
                .ok_or_else(|| {
                    conflict(
                        "composition_state",
                        "Publique a primeira revisão antes de criar outra. Nada foi gravado.",
                    )
                })?;
            let next = revisions.iter().map(|r| r.revision).max().unwrap_or(0) + 1;
            done(
                tx.pricing_revision_insert(tenant, set, next, &current.fields, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("pricing_set_derived", "pricing_parameter_set", set)
                    .after("revisao", next)
                    .after("revisao_origem", current.revision),
            )
            .await?;
            Ok((
                format!(
                    "Revisão {next} criada em rascunho a partir da revisão {}. A revisão publicada continua valendo até outra pessoa publicar esta.",
                    current.revision
                ),
                Some(set),
            ))
        }
        CompositionCommand::PublishParameterRevision {
            set_id,
            revision,
            expected_version,
            ..
        } => {
            let set = id(set_id)?;
            let s = tx
                .pricing_set_lock(tenant, set)
                .await?
                .ok_or_else(unavailable_composition)?;
            tx.composition_graph_lock(tenant).await?;
            let book = Book::load(tx, tenant).await?;
            let r = book
                .set_revisions
                .iter()
                .find(|r| r.set_id == set && r.revision == *revision)
                .ok_or_else(unavailable_composition)?
                .clone();
            if r.status != "draft" || r.version != *expected_version {
                return Err(version_conflict());
            }
            if r.editors.contains(&actor.id) {
                return Err(segregation());
            }
            parameters(&r.fields)
                .and_then(|p| p.validate())
                .map_err(rule)?;
            done(
                tx.pricing_revision_publish(tenant, set, *revision, *expected_version, actor.id)
                    .await?,
            )?;
            // Cálculos de todas as composições publicadas vigentes sob esta revisão.
            let current: Vec<(Uuid, i32)> = book
                .compositions
                .values()
                .filter(|c| c.status == "active")
                .filter_map(|c| book.current_published(c.id).map(|r| (c.id, r)))
                .collect();
            if current.len() > RECALC_LIMIT {
                return Err(input(format!(
                    "A empresa tem mais de {RECALC_LIMIT} composições publicadas; o cálculo em lote acima desse limite ainda não está disponível."
                )));
            }
            let mut published = r.clone();
            published.status = "published".into();
            let (mut recorded, mut problems) = (0, vec![]);
            for (c, rev) in &current {
                match record_calculation(tx, tenant, &book, *c, *rev, &published, actor.id).await? {
                    Ok(_) => recorded += 1,
                    Err(text) => problems.push(text),
                }
            }
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("pricing_set_published", "pricing_parameter_set", set)
                    .versions(Some(s.version), s.version + 1)
                    .after("revisao", *revision)
                    .after("calculos", recorded)
                    .after("sem_calculo", problems.len()),
            )
            .await?;
            let mut message = format!(
                "Revisão {revision} de {} publicada. {recorded} composições calculadas e registradas com estes parâmetros; os cálculos de outros conjuntos não mudam.",
                s.name
            );
            if !problems.is_empty() {
                message.push_str(&format!(
                    " Sem cálculo para {}: {}",
                    problems.len(),
                    problems.join(" ")
                ));
            }
            Ok((message, Some(set)))
        }
        CompositionCommand::CreateComposition {
            code,
            description,
            unit,
            kind,
            edition_id,
            ..
        } => {
            let code = code.trim().to_owned();
            let valid = !code.is_empty()
                && code.len() <= 40
                && code
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
                && code
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c));
            if !valid {
                return Err(input(
                    "Informe o código com até 40 letras, números, ponto, barra, hífen ou sublinhado, começando por letra ou número.",
                ));
            }
            let description = line_text(description, 2, 300, "a descrição")?;
            let unit = MeasureUnit::from_str(unit.trim())
                .map_err(|_| input("Escolha a unidade do serviço."))?;
            let kind = kind.ok_or_else(|| input("Escolha se é serviço ou transporte."))?;
            let edition = Uuid::parse_str(edition_id)
                .map_err(|_| input("Escolha uma edição disponível do catálogo."))?;
            let found = tx.catalog_edition(tenant, edition, false).await?;
            let usable = found
                .as_ref()
                .is_some_and(|e| e.status == "published" && e.withdrawn_at.is_none());
            // Revisão 017, M-4: o histórico guarda o rótulo da edição, não o identificador.
            let edition_text = found
                .map(|e| {
                    format!(
                        "{} {}, {}, revisão {}",
                        Competence::from_str(&e.competence)
                            .map(|c| c.to_string())
                            .unwrap_or_else(|_| e.competence.clone()),
                        e.locality_label,
                        regime_label(&e.regime),
                        e.revision
                    )
                })
                .unwrap_or_default();
            if !usable {
                return Err(input(
                    "Escolha uma edição disponibilizada e não retirada do catálogo.",
                ));
            }
            let new = Uuid::new_v4();
            done(
                tx.composition_insert(
                    tenant,
                    new,
                    &code,
                    &description,
                    unit.symbol(),
                    kind.as_str(),
                    actor.id,
                )
                .await?,
            )?;
            done(
                tx.composition_revision_insert(
                    tenant,
                    new,
                    1,
                    &RevisionFields {
                        edition_id: edition,
                        cost_mode: "formula".into(),
                        ..RevisionFields::default()
                    },
                    actor.id,
                )
                .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("composition_created", "composition", new)
                    .versions(None, 1)
                    .after("codigo", code.as_str())
                    .after("unidade", unit.symbol())
                    .after("edicao", edition_text),
            )
            .await?;
            Ok((
                format!(
                    "Composição {code} criada em rascunho. Inclua os componentes ou escolha custo informado."
                ),
                Some(new),
            ))
        }
        CompositionCommand::SaveDraft {
            composition_id,
            revision,
            expected_version,
            draft,
            ..
        } => {
            let composition = id(composition_id)?;
            let c = tx
                .composition_lock(tenant, composition)
                .await?
                .ok_or_else(unavailable_composition)?;
            if c.status != "active" {
                return Err(conflict(
                    "composition_state",
                    "Composição arquivada não muda. Nada foi gravado.",
                ));
            }
            tx.composition_graph_lock(tenant).await?;
            let mut book = Book::load(tx, tenant).await?;
            if let Ok(e) = Uuid::parse_str(&draft.edition_id) {
                book.load_edition(tx, tenant, e).await?;
            }
            let r = book
                .revisions
                .get(&(composition, *revision))
                .ok_or_else(unavailable_composition)?
                .clone();
            if r.status != "draft" || r.version != *expected_version {
                return Err(version_conflict());
            }
            let (fields, components) = draft_parts(&book, composition, draft)?;
            // Ciclo e profundidade pelo grafo atual com os novos filhos.
            let mut graph = book.graph();
            let mut others: Vec<Uuid> = book
                .revisions
                .values()
                .filter(|x| x.composition_id == composition && x.status == "published")
                .flat_map(|x| {
                    book.components
                        .get(&(composition, x.revision))
                        .into_iter()
                        .flatten()
                        .filter_map(|k| k.child_id)
                })
                .collect();
            others.extend(components.iter().filter_map(|k| k.child_id));
            graph.remove(&composition);
            rules::check_graph(&graph, composition, &c.code, &others).map_err(rule)?;
            // Estrutura e preços conferidos com parâmetros neutros; com cada conjunto
            // publicado, o problema aparece na prévia sem impedir o rascunho.
            Calculator::new(&book, &neutral())
                .cost_with(composition, &fields, &components, 0)
                .map_err(|f| rule(f.error).with_prefix(&format!("Composição {}", f.code)))?;
            done(
                tx.composition_revision_update(
                    tenant,
                    composition,
                    *revision,
                    *expected_version,
                    &fields,
                    actor.id,
                )
                .await?,
            )?;
            done(
                tx.composition_components_replace(tenant, composition, *revision, &components)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("composition_draft_saved", "composition", composition)
                    .versions(Some(*expected_version), expected_version + 1)
                    .after("revisao", *revision)
                    .after("modo", fields.cost_mode.as_str())
                    .after("componentes", components.len())
                    .after(
                        "custo_informado",
                        fields.informed_cost.clone().unwrap_or_default().as_str(),
                    ),
            )
            .await?;
            Ok((
                format!(
                    "Rascunho da revisão {revision} de {} salvo com {} componentes. Confira a prévia; outra pessoa com a permissão de revisão publica.",
                    c.code,
                    components.len()
                ),
                Some(composition),
            ))
        }
        CompositionCommand::DeriveRevision {
            composition_id,
            expected_version,
            ..
        } => {
            let composition = id(composition_id)?;
            let c = tx
                .composition_lock(tenant, composition)
                .await?
                .ok_or_else(unavailable_composition)?;
            if c.version != *expected_version {
                return Err(version_conflict());
            }
            if c.status != "active" {
                return Err(conflict(
                    "composition_state",
                    "Composição arquivada não recebe nova revisão. Nada foi gravado.",
                ));
            }
            tx.composition_graph_lock(tenant).await?;
            let book = Book::load(tx, tenant).await?;
            if book.draft_of(composition).is_some() {
                return Err(conflict(
                    "composition_state",
                    "Esta composição já tem um rascunho. Edite o rascunho existente. Nada foi gravado.",
                ));
            }
            let current = book.current_published(composition).ok_or_else(|| {
                conflict(
                    "composition_state",
                    "Publique a primeira revisão antes de criar outra. Nada foi gravado.",
                )
            })?;
            let base = book.revisions[&(composition, current)].clone();
            let next = book
                .revisions
                .keys()
                .filter(|(c, _)| *c == composition)
                .map(|(_, r)| *r)
                .max()
                .unwrap_or(0)
                + 1;
            let mut repinned = vec![];
            let components: Vec<StoredComponent> = book
                .components
                .get(&(composition, current))
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut k| {
                    if let Some(child) = k.child_id
                        && let Some(now) = book.current_published(child)
                        && Some(now) != k.child_revision
                    {
                        repinned.push(format!("{} passa para a revisão {now}", book.code(child)));
                        k.child_revision = Some(now);
                    }
                    k
                })
                .collect();
            let mut fields = base.fields.clone();
            let mut notes = repinned.clone();
            if !book.edition_usable(fields.edition_id) {
                notes.push("a edição do catálogo foi retirada de novas escolhas; escolha outra antes de salvar".into());
            }
            done(
                tx.composition_revision_insert(tenant, composition, next, &fields, actor.id)
                    .await?,
            )?;
            done(
                tx.composition_components_replace(tenant, composition, next, &components)
                    .await?,
            )?;
            fields.cost_mode.clear();
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("composition_revision_derived", "composition", composition)
                    .after("revisao", next)
                    .after("revisao_origem", current)
                    .after("filhas_atualizadas", repinned.len()),
            )
            .await?;
            let mut message = format!(
                "Revisão {next} de {} criada em rascunho a partir da revisão {current}. A revisão publicada e seus cálculos continuam valendo.",
                c.code
            );
            if !notes.is_empty() {
                message.push_str(&format!(" Atenção: {}.", notes.join("; ")));
            }
            Ok((message, Some(composition)))
        }
        CompositionCommand::PublishRevision {
            composition_id,
            revision,
            expected_version,
            ..
        } => {
            let composition = id(composition_id)?;
            let c = tx
                .composition_lock(tenant, composition)
                .await?
                .ok_or_else(unavailable_composition)?;
            tx.composition_graph_lock(tenant).await?;
            let book = Book::load(tx, tenant).await?;
            let r = book
                .revisions
                .get(&(composition, *revision))
                .ok_or_else(unavailable_composition)?
                .clone();
            if r.status != "draft" || r.version != *expected_version {
                return Err(version_conflict());
            }
            if r.editors.contains(&actor.id) {
                return Err(segregation());
            }
            if c.status != "active" {
                return Err(conflict(
                    "composition_state",
                    "Composição arquivada não é publicada. Nada foi gravado.",
                ));
            }
            if !book.edition_usable(r.fields.edition_id) {
                return Err(conflict(
                    "composition_state",
                    "A edição do catálogo deste rascunho foi retirada de novas escolhas. Peça a quem prepara que escolha outra edição. Nada foi gravado.",
                ));
            }
            let components = book
                .components
                .get(&(composition, *revision))
                .cloned()
                .unwrap_or_default();
            for k in &components {
                if let Some(child) = k.child_id
                    && book.current_published(child) != k.child_revision
                {
                    return Err(conflict(
                        "composition_state",
                        format!(
                            "A composição {} usada no componente {} tem revisão publicada mais nova ou foi arquivada. Peça a quem prepara que salve o rascunho de novo para fixar a revisão vigente. Nada foi gravado.",
                            book.code(child),
                            k.position
                        ),
                    ));
                }
            }
            Calculator::new(&book, &neutral())
                .revision(composition, *revision, 0)
                .map_err(|f| rule(f.error).with_prefix(&format!("Composição {}", f.code)))?;
            done(
                tx.composition_revision_publish(
                    tenant,
                    composition,
                    *revision,
                    *expected_version,
                    actor.id,
                )
                .await?,
            )?;
            let mut recorded = vec![];
            let mut problems = vec![];
            for (set, set_rev) in book.published_sets() {
                match record_calculation(
                    tx,
                    tenant,
                    &book,
                    composition,
                    *revision,
                    set_rev,
                    actor.id,
                )
                .await?
                {
                    Ok(pu) => recorded.push(format!("{}: PU R$ {}", set.name, pt(&pu))),
                    Err(text) => problems.push(format!("{}: {text}", set.name)),
                }
            }
            if !problems.is_empty() {
                // Publicação sem o cálculo de um conjunto publicado deixaria o preço sem
                // registro: a publicação inteira é desfeita.
                return Err(input(format!(
                    "A revisão não foi publicada porque não pode ser calculada com todos os conjuntos publicados. {}",
                    problems.join(" ")
                )));
            }
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("composition_published", "composition", composition)
                    .versions(Some(c.version), c.version + 1)
                    .after("revisao", *revision)
                    .after("calculos", recorded.len()),
            )
            .await?;
            let dependents = uses_of(&book, composition);
            let mut message = format!("Revisão {revision} de {} publicada.", c.code);
            if recorded.is_empty() {
                message.push_str(" Nenhum conjunto de parâmetros publicado: o preço será calculado quando um conjunto for publicado.");
            } else {
                message.push_str(&format!(" Cálculos registrados: {}.", recorded.join("; ")));
            }
            if !dependents.is_empty() {
                message.push_str(&format!(
                    " {} composições usam esta e continuam na revisão que fixaram até receberem nova revisão.",
                    dependents.len()
                ));
            }
            Ok((message, Some(composition)))
        }
        CompositionCommand::Archive {
            composition_id,
            expected_version,
            reason,
            ..
        } => {
            let composition = id(composition_id)?;
            let reason = line_text(reason, 10, 500, "o motivo do arquivamento")?;
            let c = tx
                .composition_lock(tenant, composition)
                .await?
                .ok_or_else(unavailable_composition)?;
            if c.version != *expected_version {
                return Err(version_conflict());
            }
            tx.composition_graph_lock(tenant).await?;
            let book = Book::load(tx, tenant).await?;
            let direct: Vec<String> = uses_of(&book, composition)
                .into_iter()
                .filter(|u| u.direct)
                .map(|u| u.text)
                .collect();
            if !direct.is_empty() {
                return Err(conflict(
                    "composition_in_use",
                    format!(
                        "A composição {} é usada por outras composições ativas e não pode ser arquivada. Usos: {}. Crie novas revisões delas sem esta composição antes de arquivar. Nada foi gravado.",
                        c.code,
                        direct.join("; ")
                    ),
                ));
            }
            done(
                tx.composition_archive(tenant, composition, *expected_version, &reason, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("composition_archived", "composition", composition)
                    .versions(Some(*expected_version), expected_version + 1)
                    .reason(&reason),
            )
            .await?;
            Ok((
                format!(
                    "Composição {} arquivada. As revisões publicadas e seus cálculos continuam consultáveis.",
                    c.code
                ),
                Some(composition),
            ))
        }
    }
}
