//! Catálogos de custos e preços de referência (issue 16).
//!
//! Regras puras, sem banco nem relógio implícito. Nenhuma regra deste módulo vem do SICOP
//! ou de norma: categorias, unidades por categoria, desatualização e o formato do arquivo
//! são decisões de produto registradas na decisão 0014, pendentes de confirmação.
//!
//! - todo preço pertence a uma edição com competência, localidade, regime e revisão;
//!   não existe "preço atual" calculado por fora da edição escolhida;
//! - preço ausente é estado próprio, nunca zero;
//! - unidades nunca são convertidas de forma implícita: a comparação entre unidades
//!   diferentes só usa uma conversão registrada para o código.
use crate::CivilDate;
use crate::decimal::{DecimalError, ExactDecimal, Factor, UnitPrice};
use crate::units::MeasureUnit;
use chrono::Datelike;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{fmt, str::FromStr};

/// Versão do conjunto de regras gravada na auditoria.
pub const RULESET: &str = "C360-CATALOGO-1";
/// Formato do arquivo de importação aceito nesta etapa.
pub const FILE_FORMAT: &str = "C360-CATALOGO-1";
/// Cabeçalho obrigatório do arquivo, nesta ordem.
pub const FILE_HEADER: [&str; 5] = [
    "codigo",
    "descricao",
    "categoria",
    "unidade",
    "preco_unitario",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum CatalogError {
    #[error("Informe a competência no formato mês/ano, de 01/1990 a 12/2100.")]
    Competence,
    #[error("Escolha uma das 27 unidades da federação.")]
    Uf,
    #[error("O código do município tem 7 dígitos e começa pelo código da UF escolhida.")]
    Municipality,
    #[error("Informe o nome do local com 2 a 120 caracteres.")]
    LocalityLabel,
    #[error("Informe o nome do catálogo com 2 a 160 caracteres.")]
    Name,
    #[error("Informe a origem (quem publica a base) com 2 a 160 caracteres.")]
    Source,
    #[error("Licença de terceiro exige o titular e a referência da autorização de uso.")]
    LicensedTerms,
    #[error(
        "Base pública de referência exige o endereço https da fonte e a data em que foi consultada."
    )]
    PublicTerms,
    #[error("Confira o endereço da fonte: ele começa com https:// e tem até 500 caracteres.")]
    Url,
    #[error("A data de consulta da fonte não pode ser futura.")]
    AccessedInFuture,
    #[error("O aviso de desatualização aceita de 1 a 60 meses.")]
    Staleness,
    #[error(
        "Código com 1 a 40 caracteres: letras sem acento, números, ponto, barra, hífen ou sublinhado, começando por letra ou número."
    )]
    Code,
    #[error("Descrição com 2 a 300 caracteres, sem quebras de linha.")]
    Description,
    #[error("Preço zero não é aceito. Deixe a célula vazia se a fonte não informa preço.")]
    ZeroPrice,
    #[error("O fator de conversão deve ser maior que zero, com até 10 casas decimais.")]
    ConversionFactor,
    #[error("A conversão liga duas unidades diferentes.")]
    SameUnit,
    #[error("Justifique a conversão com 10 a 500 caracteres.")]
    Justification,
    #[error("O motivo precisa de 10 a 500 caracteres.")]
    Reason,
}

/// Mês de referência da edição. Nunca é um instante nem um dia do mês.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Competence {
    year: u16,
    month: u8,
}

impl Competence {
    pub fn new(year: u16, month: u8) -> Result<Self, CatalogError> {
        if (1990..=2100).contains(&year) && (1..=12).contains(&month) {
            Ok(Self { year, month })
        } else {
            Err(CatalogError::Competence)
        }
    }
    pub fn of(date: CivilDate) -> Result<Self, CatalogError> {
        let d = date.as_naive_date();
        Self::new(
            u16::try_from(d.year()).map_err(|_| CatalogError::Competence)?,
            d.month() as u8,
        )
    }
    pub const fn year(self) -> u16 {
        self.year
    }
    pub const fn month(self) -> u8 {
        self.month
    }
    /// Texto canônico `AAAA-MM`.
    pub fn canonical(self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }
    /// Primeiro dia do mês, como o banco guarda.
    pub fn first_day(self) -> String {
        format!("{:04}-{:02}-01", self.year, self.month)
    }
    /// Meses de `self` até `later`; negativo quando `later` é anterior.
    pub fn months_until(self, later: Self) -> i32 {
        (i32::from(later.year) * 12 + i32::from(later.month))
            - (i32::from(self.year) * 12 + i32::from(self.month))
    }
}

impl FromStr for Competence {
    type Err = CatalogError;
    /// Aceita `AAAA-MM` (canônico) ou `AAAA-MM-01` (como o banco guarda).
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value
            .strip_suffix("-01")
            .filter(|v| v.len() == 7)
            .unwrap_or(value);
        let bytes = value.as_bytes();
        if bytes.len() != 7
            || bytes[4] != b'-'
            || !bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || b.is_ascii_digit())
        {
            return Err(CatalogError::Competence);
        }
        let year = value[..4].parse().map_err(|_| CatalogError::Competence)?;
        let month = value[5..].parse().map_err(|_| CatalogError::Competence)?;
        Self::new(year, month)
    }
}

/// Exibição pt-BR `MM/AAAA`.
impl fmt::Display for Competence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}/{:04}", self.month, self.year)
    }
}

impl Serialize for Competence {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.canonical())
    }
}
impl<'de> Deserialize<'de> for Competence {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Unidades da federação com o código IBGE de dois dígitos.
pub const UF_CODES: [(&str, &str); 27] = [
    ("AC", "12"),
    ("AL", "27"),
    ("AM", "13"),
    ("AP", "16"),
    ("BA", "29"),
    ("CE", "23"),
    ("DF", "53"),
    ("ES", "32"),
    ("GO", "52"),
    ("MA", "21"),
    ("MG", "31"),
    ("MS", "50"),
    ("MT", "51"),
    ("PA", "15"),
    ("PB", "25"),
    ("PE", "26"),
    ("PI", "22"),
    ("PR", "41"),
    ("RJ", "33"),
    ("RN", "24"),
    ("RO", "11"),
    ("RR", "14"),
    ("RS", "43"),
    ("SC", "42"),
    ("SE", "28"),
    ("SP", "35"),
    ("TO", "17"),
];

pub fn uf(value: &str) -> Result<&'static str, CatalogError> {
    let v = value.trim();
    UF_CODES
        .iter()
        .find(|(u, _)| *u == v)
        .map(|(u, _)| *u)
        .ok_or(CatalogError::Uf)
}

/// Município opcional: 7 dígitos com o prefixo IBGE da UF.
pub fn municipality(uf_value: &str, code: &str) -> Result<Option<String>, CatalogError> {
    let code = code.trim();
    if code.is_empty() {
        return Ok(None);
    }
    let prefix = UF_CODES
        .iter()
        .find(|(u, _)| *u == uf_value)
        .map(|(_, c)| *c)
        .ok_or(CatalogError::Uf)?;
    if code.len() == 7 && code.bytes().all(|b| b.is_ascii_digit()) && code.starts_with(prefix) {
        Ok(Some(code.to_owned()))
    } else {
        Err(CatalogError::Municipality)
    }
}

/// Texto de uma linha, aparado, sem caracteres de controle, com tamanho em caracteres.
pub fn line(
    value: &str,
    min: usize,
    max: usize,
    error: CatalogError,
) -> Result<String, CatalogError> {
    let v = value.trim();
    let n = v.chars().count();
    if n < min || n > max || v.chars().any(char::is_control) {
        Err(error)
    } else {
        Ok(v.to_owned())
    }
}

/// Regime informado pela fonte. Não é interpretação legal da desoneração.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PayrollRegime {
    WithPayrollRelief,
    WithoutPayrollRelief,
    NotApplicable,
}

impl PayrollRegime {
    pub const ALL: [Self; 3] = [
        Self::WithoutPayrollRelief,
        Self::WithPayrollRelief,
        Self::NotApplicable,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WithPayrollRelief => "with_payroll_relief",
            Self::WithoutPayrollRelief => "without_payroll_relief",
            Self::NotApplicable => "not_applicable",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::WithPayrollRelief => "Desonerado",
            Self::WithoutPayrollRelief => "Não desonerado",
            Self::NotApplicable => "Regime não se aplica",
        }
    }
}

/// Categorias fixadas pela issue 16.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CatalogCategory {
    Material,
    Labor,
    Equipment,
    Service,
    Transport,
}

impl CatalogCategory {
    pub const ALL: [Self; 5] = [
        Self::Material,
        Self::Labor,
        Self::Equipment,
        Self::Service,
        Self::Transport,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Material => "material",
            Self::Labor => "labor",
            Self::Equipment => "equipment",
            Self::Service => "service",
            Self::Transport => "transport",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    /// Grafia da coluna `categoria` do arquivo.
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Material => "material",
            Self::Labor => "mao_de_obra",
            Self::Equipment => "equipamento",
            Self::Service => "servico",
            Self::Transport => "transporte",
        }
    }
    pub fn from_file(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.file_name() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Labor => "Mão de obra",
            Self::Equipment => "Equipamento",
            Self::Service => "Serviço",
            Self::Transport => "Transporte",
        }
    }
    /// Unidades aceitas na categoria (decisão 0014, C5). O banco repete a mesma tabela.
    pub const fn allows(self, unit: MeasureUnit) -> bool {
        use MeasureUnit as U;
        match self {
            Self::Labor | Self::Equipment => matches!(unit, U::Hour | U::Month),
            Self::Transport => matches!(
                unit,
                U::TonneKilometre | U::CubicMetreKilometre | U::Kilometre | U::Unit
            ),
            Self::Material => !matches!(
                unit,
                U::Hour | U::Month | U::TonneKilometre | U::CubicMetreKilometre
            ),
            Self::Service => !matches!(unit, U::TonneKilometre | U::CubicMetreKilometre),
        }
    }
    /// Unidades aceitas, para a mensagem de erro.
    pub fn allowed_text(self) -> String {
        MeasureUnit::ALL
            .into_iter()
            .filter(|u| self.allows(*u))
            .map(MeasureUnit::symbol)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Unidade escrita no arquivo. Aceita o símbolo exato ou uma das grafias sem acento
/// listadas no formato; qualquer outro texto é recusado (sem maiúsculas alternativas).
pub fn file_unit(value: &str) -> Option<MeasureUnit> {
    use MeasureUnit as U;
    let alias = match value {
        "m2" => Some(U::SquareMetre),
        "m3" => Some(U::CubicMetre),
        "l" => Some(U::Litre),
        "mes" => Some(U::Month),
        "tkm" | "t.km" => Some(U::TonneKilometre),
        "m3km" | "m3.km" => Some(U::CubicMetreKilometre),
        _ => None,
    };
    alias.or_else(|| value.parse().ok())
}

/// Código do item como a fonte o escreve; maiúsculas e minúsculas não são fundidas.
pub fn item_code(value: &str) -> Result<String, CatalogError> {
    let v = value.trim();
    let mut chars = v.chars();
    let ok = (1..=40).contains(&v.len())
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'));
    if ok {
        Ok(v.to_owned())
    } else {
        Err(CatalogError::Code)
    }
}

pub fn item_description(value: &str) -> Result<String, CatalogError> {
    line(value, 2, 300, CatalogError::Description)
}

/// Preço de referência de um item numa edição. `None` é "sem preço nesta edição".
pub fn reference_price(value: Option<UnitPrice>) -> Result<Option<UnitPrice>, CatalogError> {
    match value {
        Some(p) if p.value().is_zero() => Err(CatalogError::ZeroPrice),
        other => Ok(other),
    }
}

/// Licença de uso da base.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum LicenseKind {
    Own,
    PublicReference,
    Licensed,
}

impl LicenseKind {
    pub const ALL: [Self; 3] = [Self::Own, Self::PublicReference, Self::Licensed];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::PublicReference => "public_reference",
            Self::Licensed => "licensed",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Own => "Base própria da empresa",
            Self::PublicReference => "Referência pública",
            Self::Licensed => "Licença de terceiro",
        }
    }
}

/// Termos validados da licença.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LicenseTerms {
    pub kind: LicenseKind,
    pub holder: Option<String>,
    pub reference: Option<String>,
    pub url: Option<String>,
    pub accessed_on: Option<CivilDate>,
    pub valid_until: Option<CivilDate>,
}

impl LicenseTerms {
    /// Confere a combinação de campos exigida por tipo. `today` vem do banco.
    pub fn validate(&self, today: CivilDate) -> Result<(), CatalogError> {
        if let Some(url) = &self.url
            && (!url.starts_with("https://")
                || url.len() > 500
                || url.len() < 12
                || url.chars().any(|c| c.is_control() || c.is_whitespace()))
        {
            return Err(CatalogError::Url);
        }
        if self.accessed_on.is_some_and(|d| d > today) {
            return Err(CatalogError::AccessedInFuture);
        }
        match self.kind {
            LicenseKind::Own => Ok(()),
            LicenseKind::PublicReference => {
                if self.url.is_some() && self.accessed_on.is_some() {
                    Ok(())
                } else {
                    Err(CatalogError::PublicTerms)
                }
            }
            LicenseKind::Licensed => {
                if self.holder.is_some() && self.reference.is_some() {
                    Ok(())
                } else {
                    Err(CatalogError::LicensedTerms)
                }
            }
        }
    }
    /// Licença vencida não impede consulta; impede nova disponibilização.
    pub fn expired(&self, today: CivilDate) -> bool {
        self.valid_until.is_some_and(|d| d < today)
    }
}

/// Situação de uma edição em relação ao mês corrente e às edições da mesma série
/// (mesmo catálogo, localidade e regime).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Freshness {
    Current {
        months_old: u32,
    },
    Outdated {
        months_old: u32,
        newer: Option<Competence>,
    },
}

impl Freshness {
    pub const fn outdated(self) -> bool {
        matches!(self, Self::Outdated { .. })
    }
}

/// Desatualizada quando há edição disponível mais recente da mesma série ou quando a
/// competência tem mais de `staleness_months` meses. Só avisa; nunca impede consulta.
pub fn freshness(
    competence: Competence,
    newest_in_series: Option<Competence>,
    current: Competence,
    staleness_months: u32,
) -> Freshness {
    let months_old = u32::try_from(competence.months_until(current).max(0)).unwrap_or(0);
    let newer = newest_in_series.filter(|n| *n > competence);
    if newer.is_some() || months_old > staleness_months {
        Freshness::Outdated { months_old, newer }
    } else {
        Freshness::Current { months_old }
    }
}

/// Texto de aviso para a tela, sempre com o mês da edição.
pub fn freshness_text(competence: Competence, f: Freshness) -> String {
    match f {
        Freshness::Current { .. } => format!("Preço de referência de {competence}."),
        Freshness::Outdated {
            months_old,
            newer: Some(n),
        } => format!(
            "Preço de referência de {competence}, de {months_old} {} atrás. Existe edição mais recente desta base: {n}. Use esta edição para histórico ou escolha a mais recente.",
            if months_old == 1 { "mês" } else { "meses" }
        ),
        Freshness::Outdated {
            months_old,
            newer: None,
        } => format!(
            "Preço de referência de {competence}, de {months_old} {} atrás. A base pode estar desatualizada; confira se há edição mais nova na fonte.",
            if months_old == 1 { "mês" } else { "meses" }
        ),
    }
}

/// Conversão registrada para um código: 1 `to` equivale a `factor` `from`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitConversion {
    pub from: MeasureUnit,
    pub to: MeasureUnit,
    pub factor: Factor,
}

impl UnitConversion {
    pub fn new(from: MeasureUnit, to: MeasureUnit, factor: Factor) -> Result<Self, CatalogError> {
        if from == to {
            return Err(CatalogError::SameUnit);
        }
        if factor.value().is_zero() {
            return Err(CatalogError::ConversionFactor);
        }
        Ok(Self { from, to, factor })
    }
    /// Liga as duas unidades, em qualquer sentido.
    pub fn links(self, a: MeasureUnit, b: MeasureUnit) -> bool {
        (self.from == a && self.to == b) || (self.from == b && self.to == a)
    }
    /// Preço por `unit_from` expresso por `unit_to`, arredondado a 6 casas (etapa de
    /// arredondamento permitida pela política para preço unitário).
    pub fn price_in(
        self,
        price: UnitPrice,
        unit_from: MeasureUnit,
        unit_to: MeasureUnit,
    ) -> Option<UnitPrice> {
        let p = price.value();
        let f = self.factor.value();
        let value = if self.from == unit_from && self.to == unit_to {
            // 1 to = f from: preço por to = preço por from × f.
            p.checked_mul(f).ok()?.round_away(6).ok()?
        } else if self.from == unit_to && self.to == unit_from {
            p.divide_rounded(f, 6).ok()?
        } else {
            return None;
        };
        UnitPrice::new(value).ok()
    }
}

/// Diferença de preço de A para B: valor (com sinal) e percentual sobre A.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PriceChange {
    pub difference: ExactDecimal,
    pub percent: Option<ExactDecimal>,
}

pub fn price_change(a: UnitPrice, b: UnitPrice) -> Result<PriceChange, DecimalError> {
    let difference = b.value().checked_sub(a.value())?;
    let percent = if a.value().is_zero() {
        None
    } else {
        Some(
            difference
                .checked_mul(ExactDecimal::from_str("100")?)?
                .divide_rounded(a.value(), 6)?,
        )
    };
    Ok(PriceChange {
        difference,
        percent,
    })
}

/// Item publicado para a comparação.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditionItem {
    pub code: String,
    pub description: String,
    pub category: CatalogCategory,
    pub unit: MeasureUnit,
    pub price: Option<UnitPrice>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ItemDiff {
    Added(EditionItem),
    Removed(EditionItem),
    Changed {
        before: EditionItem,
        after: EditionItem,
        /// Preço de A na unidade de B, quando as unidades diferem e há conversão.
        comparable_before: Option<UnitPrice>,
        change: Option<PriceChange>,
        unit_changed: bool,
        convertible: bool,
        description_changed: bool,
    },
}

/// Comparação de duas edições escolhidas. Devolve diferenças ordenadas por código e a
/// contagem de itens iguais.
pub fn compare_editions(
    a: &[EditionItem],
    b: &[EditionItem],
    conversions: &BTreeMap<String, Vec<UnitConversion>>,
) -> (Vec<ItemDiff>, usize) {
    let before: BTreeMap<&str, &EditionItem> = a.iter().map(|i| (i.code.as_str(), i)).collect();
    let after: BTreeMap<&str, &EditionItem> = b.iter().map(|i| (i.code.as_str(), i)).collect();
    let mut out = Vec::new();
    let mut same = 0;
    let mut codes: Vec<&str> = before.keys().chain(after.keys()).copied().collect();
    codes.sort_unstable();
    codes.dedup();
    for code in codes {
        match (before.get(code), after.get(code)) {
            (Some(x), None) => out.push(ItemDiff::Removed((*x).clone())),
            (None, Some(y)) => out.push(ItemDiff::Added((*y).clone())),
            (Some(x), Some(y)) => {
                let unit_changed = x.unit != y.unit;
                let conversion = conversions
                    .get(code)
                    .and_then(|list| list.iter().find(|c| c.links(x.unit, y.unit)));
                let comparable_before = match (x.price, unit_changed) {
                    (Some(p), false) => Some(p),
                    (Some(p), true) => conversion.and_then(|c| c.price_in(p, x.unit, y.unit)),
                    (None, _) => None,
                };
                let change = match (comparable_before, y.price) {
                    (Some(p), Some(q)) => price_change(p, q).ok(),
                    _ => None,
                };
                let description_changed = x.description != y.description;
                let price_differs = x.price.is_some() != y.price.is_some()
                    || change.is_some_and(|c| !c.difference.is_zero());
                if unit_changed || description_changed || price_differs || x.category != y.category
                {
                    out.push(ItemDiff::Changed {
                        before: (*x).clone(),
                        after: (*y).clone(),
                        comparable_before,
                        change,
                        unit_changed,
                        convertible: !unit_changed || conversion.is_some(),
                        description_changed,
                    });
                } else {
                    same += 1;
                }
            }
            (None, None) => {}
        }
    }
    (out, same)
}

/// Linha canônica do conteúdo, usada no hash que o revisor confere.
pub fn canonical_line(item: &EditionItem) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        item.code,
        item.description,
        item.category.as_str(),
        item.unit.symbol(),
        item.price.map(|p| p.to_string()).unwrap_or_default()
    )
}

/// Situação de uma importação. Cada envio é uma tentativa imutável; corrigir é enviar
/// de novo (a anterior é descartada).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    Validating,
    Ready,
    Invalid,
    Failed,
    Published,
    Discarded,
}

impl ImportStatus {
    pub const ALL: [Self; 6] = [
        Self::Validating,
        Self::Ready,
        Self::Invalid,
        Self::Failed,
        Self::Published,
        Self::Discarded,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Validating => "validating",
            Self::Ready => "ready",
            Self::Invalid => "invalid",
            Self::Failed => "failed",
            Self::Published => "published",
            Self::Discarded => "discarded",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Validating => "Em conferência",
            Self::Ready => "Pronta para revisão",
            Self::Invalid => "Com linhas a corrigir",
            Self::Failed => "Arquivo não pôde ser lido",
            Self::Published => "Disponibilizada",
            Self::Discarded => "Descartada",
        }
    }
    /// Transições permitidas. O banco repete a mesma tabela.
    pub const fn can_become(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Validating, Self::Ready | Self::Invalid | Self::Failed)
                | (Self::Ready, Self::Published | Self::Discarded)
                | (Self::Invalid | Self::Failed, Self::Discarded)
        )
    }
    /// Ainda ocupa a edição: impede outro envio até ser descartada.
    pub const fn active(self) -> bool {
        matches!(self, Self::Validating | Self::Ready | Self::Invalid)
    }
}

/// Permissões de catálogo no nível da empresa, por pessoa (decisão 0014, C2).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
pub enum CatalogCapability {
    #[serde(rename = "catalog_view")]
    View,
    #[serde(rename = "catalog_manage")]
    Manage,
    #[serde(rename = "catalog_review")]
    Review,
}

impl CatalogCapability {
    pub const ALL: [Self; 3] = [Self::View, Self::Manage, Self::Review];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::View => "catalog_view",
            Self::Manage => "catalog_manage",
            Self::Review => "catalog_review",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::View => "Consultar catálogos",
            Self::Manage => "Preparar edições de catálogo",
            Self::Review => "Revisar e disponibilizar edições",
        }
    }
}

/// Capacidades efetivas. O administrador consulta (com verificação em duas etapas), mas
/// não prepara nem disponibiliza sem concessão expressa.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CatalogAbilities {
    pub view: bool,
    pub manage: bool,
    pub review: bool,
}

impl CatalogAbilities {
    pub fn resolve(granted: &[CatalogCapability], administrator: bool, mfa: bool) -> Self {
        let manage = granted.contains(&CatalogCapability::Manage);
        let review = granted.contains(&CatalogCapability::Review);
        Self {
            view: granted.contains(&CatalogCapability::View)
                || manage
                || review
                || (administrator && mfa),
            manage,
            review,
        }
    }
}

/// Segregação da disponibilização: quem revisa não criou a edição, não enviou o
/// arquivo nem registrou conversão usada por ele.
pub fn independent_reviewer(
    reviewer: uuid::Uuid,
    edition_author: uuid::Uuid,
    import_author: uuid::Uuid,
    conversion_authors: &[uuid::Uuid],
) -> bool {
    reviewer != edition_author
        && reviewer != import_author
        && !conversion_authors.contains(&reviewer)
}
