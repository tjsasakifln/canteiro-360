//! Carteira de empreendimentos, obras e ativos (issue 12).
//!
//! - Coordenadas em decimal exato com até 7 casas; ausência nunca é preenchida, estimada
//!   ou deduzida do município (OP02).
//! - Rateio de localidade da obra: percentuais com até 6 casas somam exatamente 100 e,
//!   quando a obra tem dimensão, as dimensões por município somam exatamente a total, na
//!   mesma unidade (ORC04, CT-08 da issue 24 reutiliza a mesma regra).
//! - Trechos e subtrechos só em obra linear, com no máximo dois níveis.
//! - Projeção do mapa privado em aritmética inteira, sem ponto flutuante.
//!
//! O mesmo código valida no navegador e no servidor.
use crate::decimal::{AllocationWeight, ExactDecimal, allocate};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Falhas de validação em português, com o motivo e o que fazer.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PortfolioError {
    #[error(
        "Use números com vírgula ou ponto decimal, sem separador de milhar. Exemplo: -27,5954."
    )]
    CoordinateFormat,
    #[error("Use até 7 casas decimais nas coordenadas.")]
    CoordinateScale,
    #[error("A latitude deve ficar entre -90 e 90. Confira o sinal e a posição da vírgula.")]
    LatitudeRange,
    #[error("A longitude deve ficar entre -180 e 180. Confira o sinal e a posição da vírgula.")]
    LongitudeRange,
    #[error(
        "Latitude e longitude parecem invertidas. No Brasil, a latitude fica entre 5 e -34 e a longitude entre -28 e -74."
    )]
    CoordinatesSwapped,
    #[error(
        "Informe latitude e longitude juntas, ou deixe as duas em branco. Nenhuma coordenada será estimada."
    )]
    CoordinatePairIncomplete,
    #[error(
        "A coordenada 0, 0 não é aceita porque costuma indicar valor não preenchido. Deixe em branco se não souber."
    )]
    CoordinatePlaceholder,
    #[error("Informe a origem da coordenada: digitada, levantamento, documento ou importação.")]
    CoordinateOriginRequired,
    #[error(
        "Esta coordenada fica fora do Brasil. Confira a localização e marque a confirmação para gravar."
    )]
    OutsideBrazil,
    #[error("Escolha o município na lista da UF. Texto livre não é aceito.")]
    Municipality,
    #[error("Informe o código com até 30 letras, números, ponto, barra ou hífen.")]
    Code,
    #[error("Informe o CEP com 8 números, ou deixe em branco.")]
    Cep,
    #[error("Informe a dimensão como número maior que zero, com até 6 casas decimais.")]
    Dimension,
    #[error("Escolha a unidade da dimensão.")]
    DimensionUnit,
    #[error("A dimensão de obra linear é informada em metros.")]
    LinearUnit,
    #[error("Via ou rodovia só se aplica a obra linear. Edificação não exige via.")]
    RoadRequiresLinear,
    #[error(
        "Trechos e subtrechos só se aplicam a obra linear. Altere a natureza da obra primeiro."
    )]
    SegmentsRequireLinear,
    #[error("Cada trecho tem um código próprio. Este código aparece mais de uma vez.")]
    SegmentDuplicate,
    #[error(
        "O subtrecho deve indicar um trecho já listado acima, que não seja outro subtrecho. São no máximo dois níveis."
    )]
    SegmentParent,
    #[error("O marco final deve ser maior que o inicial, e os marcos não podem ser negativos.")]
    SegmentChainage,
    #[error("A extensão do trecho deve ser maior que zero, com até 6 casas decimais.")]
    SegmentExtension,
    #[error("Uma obra admite até 200 trechos e subtrechos.")]
    SegmentCount,
    #[error("A descrição do trecho tem até 300 caracteres, sem quebras de linha.")]
    SegmentDescription,
    #[error("Informe de 1 a 200 municípios no rateio.")]
    AllocationCount,
    #[error("Cada município aparece uma vez no rateio. Some as parcelas na mesma linha.")]
    DuplicateMunicipality,
    #[error("Cada percentual deve ser maior que 0 e no máximo 100, com até 6 casas decimais.")]
    AllocationPercent,
    #[error("A obra tem dimensão total: informe a dimensão de cada município, maior que zero.")]
    AllocationDimensionMissing,
    #[error(
        "A obra não tem dimensão total: deixe a dimensão por município em branco, ou informe a dimensão da obra primeiro."
    )]
    AllocationDimensionUnexpected,
    #[error("{0}")]
    AllocationOpen(String),
    #[error("Para calcular os percentuais, informe dimensões maiores que zero em todas as linhas.")]
    SuggestionWeights,
}

macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
        /// Em JSON, o mesmo texto gravado na base e usado nas listas de escolha.
        pub enum $name { $(#[serde(rename = $text)] $variant,)+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text,)+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

choice!(
    /// Natureza da obra (ORC04): edificação não exige via; obra linear admite trechos.
    WorkNature {
        Building = "building", "Edificação";
        Linear = "linear", "Obra linear (via, rede, duto ou linha)";
        Other = "other", "Outra";
    }
);
choice!(
    /// Tipo do ativo privado em que a obra acontece (OP02).
    AssetKind {
        Building = "building", "Edificação";
        Land = "land", "Terreno";
        Road = "road", "Via";
        Network = "network", "Rede";
        Equipment = "equipment", "Equipamento";
        Other = "other", "Outro";
    }
);
choice!(
    /// Situação do ativo: próprio, locado ou de terceiro.
    Tenure {
        Owned = "owned", "Próprio";
        Leased = "leased", "Locado";
        ThirdParty = "third_party", "De terceiro";
    }
);
choice!(
    /// De onde veio a coordenada.
    CoordinateOrigin {
        Manual = "manual", "Digitada";
        Survey = "survey", "Levantamento";
        Document = "document", "Documento";
        Import = "import", "Importação";
    }
);
choice!(
    /// Unidade da dimensão da obra. Não há conversão entre unidades.
    DimensionUnit {
        Metre = "m", "m";
        SquareMetre = "m2", "m²";
        Unit = "un", "un";
    }
);

/// Siglas de UF e o prefixo de 2 dígitos dos códigos de município.
pub const UF_CODES: [(&str, &str); 27] = [
    ("RO", "11"),
    ("AC", "12"),
    ("AM", "13"),
    ("RR", "14"),
    ("PA", "15"),
    ("AP", "16"),
    ("TO", "17"),
    ("MA", "21"),
    ("PI", "22"),
    ("CE", "23"),
    ("RN", "24"),
    ("PB", "25"),
    ("PE", "26"),
    ("AL", "27"),
    ("SE", "28"),
    ("BA", "29"),
    ("MG", "31"),
    ("ES", "32"),
    ("RJ", "33"),
    ("SP", "35"),
    ("PR", "41"),
    ("SC", "42"),
    ("RS", "43"),
    ("MS", "50"),
    ("MT", "51"),
    ("GO", "52"),
    ("DF", "53"),
];

/// UF do código de município, pelo prefixo.
pub fn uf_of(code: &str) -> Option<&'static str> {
    UF_CODES
        .iter()
        .find(|(_, prefix)| code.starts_with(prefix))
        .map(|(uf, _)| *uf)
}

/// Código de município de 7 dígitos com prefixo de UF. A existência é conferida na tabela.
pub fn municipality_code(value: &str) -> Result<String, PortfolioError> {
    let value = value.trim();
    if value.len() == 7 && value.bytes().all(|b| b.is_ascii_digit()) && uf_of(value).is_some() {
        Ok(value.to_owned())
    } else {
        Err(PortfolioError::Municipality)
    }
}

/// Texto curto sem quebras de linha; vazio vira `None`.
pub fn optional_text(value: &str, max: usize) -> Option<Result<String, ()>> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some(
        if value.chars().count() > max || value.chars().any(char::is_control) {
            Err(())
        } else {
            Ok(value.to_owned())
        },
    )
}

/// Código opcional em maiúsculas: letras, números, ponto, barra, sublinhado e hífen.
pub fn code(value: &str) -> Result<Option<String>, PortfolioError> {
    let value = value.trim().to_uppercase();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() <= 30
        && value
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"._/-".contains(&b))
    {
        Ok(Some(value))
    } else {
        Err(PortfolioError::Code)
    }
}

/// CEP opcional com 8 números; pontuação é retirada.
pub fn cep(value: &str) -> Result<Option<String>, PortfolioError> {
    let digits: String = value
        .chars()
        .filter(|c| !matches!(c, '-' | '.' | ' '))
        .collect();
    if digits.is_empty() {
        return Ok(None);
    }
    if digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_digit()) {
        Ok(Some(digits))
    } else {
        Err(PortfolioError::Cep)
    }
}

/// Número digitado em português (vírgula decimal) ou com ponto decimal. Não aceita
/// separador de milhar, notação científica, espaços nem símbolos.
pub fn parse_number(value: &str) -> Option<ExactDecimal> {
    let value = value.trim();
    let (negative, body) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let commas = body.matches(',').count();
    let dots = body.matches('.').count();
    if commas + dots > 1 || body.is_empty() {
        return None;
    }
    let body = body.replace(',', ".");
    let (integer, fraction) = body.split_once('.').unwrap_or((&body, ""));
    if integer.is_empty()
        || !integer.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || (body.contains('.') && fraction.is_empty())
    {
        return None;
    }
    let integer = integer.trim_start_matches('0');
    let integer = if integer.is_empty() { "0" } else { integer };
    let canonical = if fraction.is_empty() {
        integer.to_owned()
    } else {
        format!("{integer}.{fraction}")
    };
    let parsed: ExactDecimal = canonical.parse().ok()?;
    if negative && !parsed.is_zero() {
        format!("-{canonical}").parse().ok()
    } else {
        Some(parsed)
    }
}

/// Exibição em português: vírgula decimal e ponto de milhar.
pub fn display(value: ExactDecimal) -> String {
    let text = value.to_string();
    let (sign, body) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.as_str()),
    };
    let (integer, fraction) = body.split_once('.').unwrap_or((body, ""));
    let mut grouped = String::new();
    for (i, c) in integer.chars().enumerate() {
        if i > 0 && (integer.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    if fraction.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped},{fraction}")
    }
}

fn positive(value: &str, scale: u32) -> Option<Option<ExactDecimal>> {
    if value.trim().is_empty() {
        return Some(None);
    }
    let parsed = parse_number(value)?;
    // NUMERIC(20,6): até 14 dígitos inteiros.
    (!parsed.is_negative()
        && !parsed.is_zero()
        && parsed.scale() <= scale
        && compare(parsed, constant("100000000000000")).is_lt())
    .then_some(Some(parsed))
}

fn compare(a: ExactDecimal, b: ExactDecimal) -> std::cmp::Ordering {
    a.as_decimal().cmp(&b.as_decimal())
}

fn abs(value: ExactDecimal) -> ExactDecimal {
    if value.is_negative() {
        ExactDecimal::ZERO.checked_sub(value).unwrap_or(value)
    } else {
        value
    }
}

fn constant(value: &str) -> ExactDecimal {
    value.parse().expect("constante decimal válida")
}

/// Ponto geográfico validado.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GeoPoint {
    pub latitude: ExactDecimal,
    pub longitude: ExactDecimal,
}

impl GeoPoint {
    /// Fora da caixa aproximada do território brasileiro: exige confirmação, não é recusado.
    pub fn outside_brazil(&self) -> bool {
        let inside = |v: ExactDecimal, min: &str, max: &str| {
            compare(v, constant(min)).is_ge() && compare(v, constant(max)).is_le()
        };
        !(inside(self.latitude, "-34", "5.5") && inside(self.longitude, "-74.5", "-28.5"))
    }
}

/// Latitude e longitude digitadas. As duas em branco: sem coordenada.
pub fn parse_point(latitude: &str, longitude: &str) -> Result<Option<GeoPoint>, PortfolioError> {
    match (latitude.trim().is_empty(), longitude.trim().is_empty()) {
        (true, true) => return Ok(None),
        (true, false) | (false, true) => return Err(PortfolioError::CoordinatePairIncomplete),
        _ => {}
    }
    let lat = parse_number(latitude).ok_or(PortfolioError::CoordinateFormat)?;
    let lon = parse_number(longitude).ok_or(PortfolioError::CoordinateFormat)?;
    if lat.scale() > 7 || lon.scale() > 7 {
        return Err(PortfolioError::CoordinateScale);
    }
    let within = |v: ExactDecimal, limit: &str| compare(abs(v), constant(limit)).is_le();
    if !within(lat, "90") {
        return Err(if within(lon, "90") {
            PortfolioError::CoordinatesSwapped
        } else {
            PortfolioError::LatitudeRange
        });
    }
    if !within(lon, "180") {
        return Err(PortfolioError::LongitudeRange);
    }
    if lat.is_zero() && lon.is_zero() {
        return Err(PortfolioError::CoordinatePlaceholder);
    }
    Ok(Some(GeoPoint {
        latitude: lat,
        longitude: lon,
    }))
}

/// Coordenada completa: ponto, origem obrigatória e confirmação fora do Brasil.
pub fn located(
    latitude: &str,
    longitude: &str,
    origin: Option<CoordinateOrigin>,
    confirm_outside: bool,
) -> Result<Option<(GeoPoint, CoordinateOrigin)>, PortfolioError> {
    let Some(point) = parse_point(latitude, longitude)? else {
        return Ok(None);
    };
    let origin = origin.ok_or(PortfolioError::CoordinateOriginRequired)?;
    if point.outside_brazil() && !confirm_outside {
        return Err(PortfolioError::OutsideBrazil);
    }
    Ok(Some((point, origin)))
}

/// Dimensão total da obra: valor positivo com unidade; obra linear em metros.
pub fn dimension(
    value: &str,
    unit: Option<DimensionUnit>,
    nature: WorkNature,
) -> Result<Option<(ExactDecimal, DimensionUnit)>, PortfolioError> {
    let Some(value) = positive(value, 6).ok_or(PortfolioError::Dimension)? else {
        return Ok(None);
    };
    let unit = unit.ok_or(PortfolioError::DimensionUnit)?;
    if nature == WorkNature::Linear && unit != DimensionUnit::Metre {
        return Err(PortfolioError::LinearUnit);
    }
    Ok(Some((value, unit)))
}

/// Linha do rateio como digitada.
#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AllocationInput {
    pub municipality: String,
    pub percent: String,
    #[serde(default)]
    pub dimension: String,
}

/// Linha do rateio validada.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllocationLine {
    pub municipality: String,
    pub percent: ExactDecimal,
    pub dimension: Option<ExactDecimal>,
}

/// Somas do rateio e diferença para fechar (positiva falta, negativa excede).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AllocationStatus {
    pub percent_sum: ExactDecimal,
    pub percent_gap: ExactDecimal,
    pub dimension_sum: Option<ExactDecimal>,
    pub dimension_gap: Option<ExactDecimal>,
}

impl AllocationStatus {
    pub fn closed(&self) -> bool {
        self.percent_gap.is_zero() && self.dimension_gap.is_none_or(ExactDecimal::is_zero)
    }

    /// "faltam 12,5% e 125 m", "excedem 10%" ou `None` quando fecha.
    pub fn gap_text(&self, unit: Option<DimensionUnit>) -> Option<String> {
        if self.closed() {
            return None;
        }
        // (verbo, valor) de cada diferença diferente de zero.
        let part = |gap: ExactDecimal, suffix: &str| -> Option<(&'static str, String)> {
            if gap.is_zero() {
                None
            } else if gap.is_negative() {
                Some(("excedem", format!("{}{suffix}", display(abs(gap)))))
            } else {
                Some(("faltam", format!("{}{suffix}", display(gap))))
            }
        };
        let unit = unit.map(|u| format!(" {}", u.label())).unwrap_or_default();
        let parts: Vec<(&str, String)> = [
            part(self.percent_gap, "%"),
            self.dimension_gap.and_then(|g| part(g, &unit)),
        ]
        .into_iter()
        .flatten()
        .collect();
        Some(match parts.as_slice() {
            [(verb, a), (other, b)] if verb == other => format!("{verb} {a} e {b}"),
            [(verb, a), (other, b)] => format!("{verb} {a} e {other} {b}"),
            [(verb, a)] => format!("{verb} {a}"),
            _ => String::new(),
        })
    }
}

/// Confere as linhas do rateio e calcula as somas, sem exigir que feche.
pub fn check_allocation(
    lines: &[AllocationInput],
    total: Option<ExactDecimal>,
) -> Result<(Vec<AllocationLine>, AllocationStatus), PortfolioError> {
    if lines.is_empty() || lines.len() > 200 {
        return Err(PortfolioError::AllocationCount);
    }
    let hundred = constant("100");
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(lines.len());
    let mut percent_sum = ExactDecimal::ZERO;
    let mut dimension_sum = ExactDecimal::ZERO;
    for line in lines {
        let municipality = municipality_code(&line.municipality)?;
        if !seen.insert(municipality.clone()) {
            return Err(PortfolioError::DuplicateMunicipality);
        }
        let percent = positive(&line.percent, 6)
            .flatten()
            .filter(|p| compare(*p, hundred).is_le())
            .ok_or(PortfolioError::AllocationPercent)?;
        let dimension = match (total, positive(&line.dimension, 6)) {
            (_, None) | (Some(_), Some(None)) => {
                return Err(if total.is_some() {
                    PortfolioError::AllocationDimensionMissing
                } else {
                    PortfolioError::Dimension
                });
            }
            (None, Some(Some(_))) => return Err(PortfolioError::AllocationDimensionUnexpected),
            (None, Some(None)) => None,
            (Some(_), Some(Some(value))) => Some(value),
        };
        percent_sum = percent_sum
            .checked_add(percent)
            .map_err(|_| PortfolioError::AllocationPercent)?;
        if let Some(value) = dimension {
            dimension_sum = dimension_sum
                .checked_add(value)
                .map_err(|_| PortfolioError::Dimension)?;
        }
        out.push(AllocationLine {
            municipality,
            percent,
            dimension,
        });
    }
    let gap = |total: ExactDecimal, sum: ExactDecimal| {
        total
            .checked_sub(sum)
            .map_err(|_| PortfolioError::Dimension)
    };
    let status = AllocationStatus {
        percent_sum,
        percent_gap: gap(hundred, percent_sum)?,
        dimension_sum: total.map(|_| dimension_sum),
        dimension_gap: total.map(|t| gap(t, dimension_sum)).transpose()?,
    };
    Ok((out, status))
}

/// Rateio que precisa fechar 100% e a dimensão total, sem tolerância.
pub fn validate_allocation(
    lines: &[AllocationInput],
    total: Option<(ExactDecimal, DimensionUnit)>,
) -> Result<Vec<AllocationLine>, PortfolioError> {
    let (lines, status) = check_allocation(lines, total.map(|t| t.0))?;
    if let Some(gap) = status.gap_text(total.map(|t| t.1)) {
        return Err(PortfolioError::AllocationOpen(format!(
            "O rateio não fecha: {gap}. Ajuste as linhas para somar 100%{}. Nada foi gravado; o rateio anterior continua valendo.",
            if total.is_some() {
                " e a dimensão total da obra"
            } else {
                ""
            }
        )));
    }
    Ok(lines)
}

/// Percentuais proporcionais às dimensões, com 6 casas, somando exatamente 100 (maiores
/// restos; o desempate segue a ordem das linhas).
pub fn suggest_percentages(
    dimensions: &[ExactDecimal],
) -> Result<Vec<ExactDecimal>, PortfolioError> {
    if dimensions.is_empty() || dimensions.iter().any(|d| d.is_zero() || d.is_negative()) {
        return Err(PortfolioError::SuggestionWeights);
    }
    let weights: Vec<AllocationWeight> = dimensions
        .iter()
        .enumerate()
        .map(|(i, weight)| AllocationWeight {
            id: format!("{i:04}"),
            position: i as u32,
            weight: *weight,
        })
        .collect();
    let allocation =
        allocate(constant("100"), &weights, 6).map_err(|_| PortfolioError::SuggestionWeights)?;
    Ok(allocation.parts.into_iter().map(|p| p.value).collect())
}

/// Trecho ou subtrecho como digitado.
#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SegmentInput {
    pub code: String,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub municipality: String,
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub extension: String,
}

/// Trecho validado.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Segment {
    pub position: i32,
    pub code: String,
    pub parent: Option<String>,
    pub description: Option<String>,
    pub municipality: Option<String>,
    pub start: Option<ExactDecimal>,
    pub end: Option<ExactDecimal>,
    pub extension: Option<ExactDecimal>,
}

/// Trechos de uma obra: só linear, códigos únicos, subtrecho de um trecho acima.
pub fn check_segments(
    nature: WorkNature,
    inputs: &[SegmentInput],
) -> Result<Vec<Segment>, PortfolioError> {
    if inputs.is_empty() {
        return Ok(vec![]);
    }
    if nature != WorkNature::Linear {
        return Err(PortfolioError::SegmentsRequireLinear);
    }
    if inputs.len() > 200 {
        return Err(PortfolioError::SegmentCount);
    }
    let mut top = BTreeSet::new();
    let mut all = BTreeSet::new();
    let mut out = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        let code = code(&input.code)?.ok_or(PortfolioError::Code)?;
        if !all.insert(code.clone()) {
            return Err(PortfolioError::SegmentDuplicate);
        }
        let parent = self::code(&input.parent)?;
        match &parent {
            Some(p) if !top.contains(p) => return Err(PortfolioError::SegmentParent),
            Some(_) => {}
            None => {
                top.insert(code.clone());
            }
        }
        let chainage = |v: &str| -> Result<Option<ExactDecimal>, PortfolioError> {
            if v.trim().is_empty() {
                return Ok(None);
            }
            let parsed = parse_number(v).ok_or(PortfolioError::SegmentChainage)?;
            if parsed.is_negative() || parsed.scale() > 6 {
                return Err(PortfolioError::SegmentChainage);
            }
            Ok(Some(parsed))
        };
        let (start, end) = (chainage(&input.start)?, chainage(&input.end)?);
        if let (Some(s), Some(e)) = (start, end)
            && !compare(e, s).is_gt()
        {
            return Err(PortfolioError::SegmentChainage);
        }
        let extension = positive(&input.extension, 6).ok_or(PortfolioError::SegmentExtension)?;
        let municipality = if input.municipality.trim().is_empty() {
            None
        } else {
            Some(municipality_code(&input.municipality)?)
        };
        let description = match optional_text(&input.description, 300) {
            None => None,
            Some(Ok(v)) => Some(v),
            Some(Err(())) => return Err(PortfolioError::SegmentDescription),
        };
        out.push(Segment {
            position: index as i32 + 1,
            code,
            parent,
            description,
            municipality,
            start,
            end,
            extension,
        });
    }
    Ok(out)
}

/// Escala inteira das coordenadas (sete casas).
const MICRO: u32 = 7;
/// Caixa mínima de 0,01 grau, para um ponto único ou pontos alinhados.
const MIN_SPAN: i128 = 100_000;

/// Posições em pixels inteiros dentro de `width` x `height` com `margin`, na ordem dos
/// pontos. Projeção equirretangular sobre a caixa envolvente dos próprios pontos.
pub fn project(points: &[GeoPoint], width: i64, height: i64, margin: i64) -> Vec<(i64, i64)> {
    let scaled: Vec<(i128, i128)> = points
        .iter()
        .filter_map(|p| {
            Some((
                p.longitude.scaled_integer(MICRO).ok()?,
                p.latitude.scaled_integer(MICRO).ok()?,
            ))
        })
        .collect();
    let Some(first) = scaled.first() else {
        return vec![];
    };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (first.0, first.0, first.1, first.1);
    for (x, y) in &scaled {
        min_x = min_x.min(*x);
        max_x = max_x.max(*x);
        min_y = min_y.min(*y);
        max_y = max_y.max(*y);
    }
    let widen = |min: &mut i128, max: &mut i128| {
        let span = *max - *min;
        if span < MIN_SPAN {
            let extra = MIN_SPAN - span;
            *min -= extra / 2;
            *max += extra - extra / 2;
        }
    };
    widen(&mut min_x, &mut max_x);
    widen(&mut min_y, &mut max_y);
    let inner_w = i128::from((width - 2 * margin).max(1));
    let inner_h = i128::from((height - 2 * margin).max(1));
    scaled
        .iter()
        .map(|(x, y)| {
            let px = (x - min_x) * inner_w / (max_x - min_x);
            let py = (max_y - y) * inner_h / (max_y - min_y);
            (
                i64::try_from(px).unwrap_or(0) + margin,
                i64::try_from(py).unwrap_or(0) + margin,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
