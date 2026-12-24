//! Composições de custo, incidências, encargos, BDI e desconto (issue 17; decisão 0015).
//!
//! Política `C360-PRECO-1`, decisão do produto registrada em docs/regras/calculos.md §3.1.
//! Nada aqui reproduz fórmula do SICOP: as regras de origem (ORC14, ORC16 a ORC18) dizem
//! *quais* dados existem; as fórmulas abaixo são do Canteiro 360.
//!
//! - valor de cada linha arredondado a 10 casas, empate afastando de zero; somas exatas;
//! - incidência = arredondar10(base × taxa ÷ 100), base declarada, sem a própria linha;
//! - custo direto = arredondar6(soma das linhas e incidências);
//! - linha com conversão e transporte: produto exato, um só arredondamento a 10 casas;
//! - PU = `negotiated_unit_price` (calculos.md §3), BDI só quando "aplicar" e a base é custo;
//!   desconto também sobre preço de venda informado (decisão 0015, P20);
//! - custo informado substitui a fórmula: as linhas ficam como apoio e não são calculadas.
use crate::decimal::{
    Coefficient, DecimalError, ExactDecimal, Factor, Money, Percent, Quantity, UnitPrice,
    negotiated_unit_price,
};
use crate::units::MeasureUnit;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

pub const PRICING_POLICY: &str = "C360-PRECO-1";
/// Limites do produto (decisão 0015, P7), não de norma.
pub const MAX_DEPTH: usize = 32;
pub const MAX_LINES: usize = 200;
const LINE_SCALE: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricingPolicy {
    C360Preco1,
}

impl PricingPolicy {
    pub fn require(value: &str) -> Result<Self, DecimalError> {
        if value == PRICING_POLICY {
            Ok(Self::C360Preco1)
        } else {
            Err(DecimalError::UnknownPolicy)
        }
    }
    pub fn as_str(self) -> &'static str {
        PRICING_POLICY
    }
}

macro_rules! choice {
    ($name:ident { $($variant:ident => $code:literal, $label:literal;)+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $code),+ } }
            pub fn label(self) -> &'static str { match self { $(Self::$variant => $label),+ } }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

choice!(ComponentCategory {
    Fuel => "fuel", "Combustível";
    Material => "material", "Material";
    Labor => "labor", "Mão de obra";
    Equipment => "equipment", "Equipamento";
    Service => "service", "Serviço";
    Transport => "transport", "Transporte";
    Incidence => "incidence", "Incidência";
});

choice!(ApplyMode {
    Apply => "apply", "Aplicar";
    Incorporated => "incorporated", "Já incorporado na fonte";
});

choice!(PriceBasis {
    DirectCost => "direct_cost", "Custo direto";
    SellingPrice => "selling_price", "Preço de venda";
});

choice!(EquipmentUse {
    Productive => "productive", "Hora produtiva";
    Unproductive => "unproductive", "Hora improdutiva";
});

choice!(CompositionKind {
    Service => "service", "Serviço";
    Transport => "transport", "Transporte";
});

impl ComponentCategory {
    /// Categorias de linha permitidas para cada categoria de item de catálogo (issue 16).
    /// Combustível é um material classificado na composição.
    pub fn allowed_for_catalog(catalog: &str) -> &'static [Self] {
        match catalog {
            "material" => &[Self::Material, Self::Fuel],
            "labor" => &[Self::Labor],
            "equipment" => &[Self::Equipment],
            "service" => &[Self::Service],
            "transport" => &[Self::Transport],
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CompositionError {
    #[error("A composição cria uma referência circular: {}. Remova um dos vínculos desse caminho.", .path.join(" → "))]
    Cycle { path: Vec<String> },
    #[error(
        "A composição passaria de 32 níveis de composições dentro de composições. Simplifique a estrutura."
    )]
    TooDeep,
    #[error("Uma composição tem no máximo 200 componentes.")]
    TooLarge,
    #[error("Informe ao menos um componente ou escolha custo informado.")]
    Empty,
    #[error(
        "O componente {position} está em {line} e o item do catálogo em {item}. Registre no catálogo a conversão entre essas unidades para este código antes de salvar."
    )]
    UnitMismatch {
        position: u32,
        line: String,
        item: String,
    },
    #[error(
        "A incidência do componente {position} não pode ter como base a própria incidência nem um subtotal de incidências. Escolha componentes ou categorias de base."
    )]
    IncidenceSelfBase { position: u32 },
    #[error(
        "A incidência do componente {position} precisa de ao menos uma base: componentes ou categorias."
    )]
    EmptyIncidenceBase { position: u32 },
    #[error(
        "A incidência do componente {position} usa como base o componente {base}, que não existe."
    )]
    MissingBase { position: u32, base: u32 },
    #[error("As incidências formam um ciclo: {}. Uma incidência não pode depender de outra que dependa dela.", .path.join(" → "))]
    IncidenceCycle { path: Vec<String> },
    #[error(
        "O componente {position} não tem preço na edição escolhida. Preço ausente não é zero: escolha outra edição ou outro item."
    )]
    MissingPrice { position: u32 },
    #[error(
        "A composição {code} tem custo informado como preço de venda e não pode compor outra composição, porque o BDI seria aplicado duas vezes. Classifique o valor como custo direto ou use outro serviço."
    )]
    SellingPriceNeedsClassification { code: String },
    #[error("A produtividade da equipe precisa ser maior que zero para os componentes de equipe.")]
    MissingProductivity,
    #[error("Os encargos estão marcados para aplicar, mas o percentual não foi informado.")]
    MissingCharges,
    #[error("O desconto deve ficar entre 0% e 100%. Para conceder crédito, use um ajuste próprio.")]
    Discount,
    #[error(
        "O BDI deve ficar entre 0% e 1.000%. Este é um limite do produto, não um limite legal."
    )]
    Bdi,
    #[error("Os encargos devem ficar entre 0% e 1.000%.")]
    Charges,
    #[error(
        "Os juros de equipamento devem ficar entre 0% e 1.000%. Este é um limite do produto, não um limite legal."
    )]
    EquipmentInterest,
    #[error("As horas por mês precisam ser maiores que zero.")]
    HoursPerMonth,
    #[error("A taxa de incidência deve ficar entre 0% e 1.000%.")]
    IncidenceRate,
    #[error("Coeficiente, custo e preço não podem ser negativos.")]
    Negative,
    #[error(
        "O valor tem mais casas decimais que o campo permite. Coeficientes e quantidades aceitam até 6 casas."
    )]
    Scale,
    #[error("O valor ou o resultado ultrapassa o limite permitido. Confira coeficientes e preços.")]
    Overflow,
    #[error(
        "O componente {position} está na categoria errada: só incidências usam a categoria Incidência, e toda incidência usa essa categoria."
    )]
    CategoryMismatch { position: u32 },
    #[error(
        "A posição {position} está repetida ou é inválida. Cada componente tem uma posição própria, a partir de 1."
    )]
    DuplicatePosition { position: u32 },
    #[error("Informe a distância em km, ou em m confirmando a conversão para km.")]
    DistanceUnit,
    #[error("{0}")]
    Decimal(DecimalError),
}

impl From<DecimalError> for CompositionError {
    fn from(value: DecimalError) -> Self {
        match value {
            DecimalError::Negative => Self::Negative,
            DecimalError::Scale => Self::Scale,
            DecimalError::Overflow | DecimalError::Precision => Self::Overflow,
            other => Self::Decimal(other),
        }
    }
}

fn hundred() -> ExactDecimal {
    ExactDecimal::from_str("100").expect("constante válida")
}

fn bounded(
    value: Percent,
    maximum: &str,
    error: CompositionError,
) -> Result<Percent, CompositionError> {
    if value.value() > ExactDecimal::from_str(maximum).expect("constante válida") {
        Err(error)
    } else {
        Ok(value)
    }
}

/// Conjunto de parâmetros de preço (ORC18), sem valor padrão vindo da fonte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceParameters {
    pub charges: Option<Percent>,
    pub charges_mode: ApplyMode,
    pub bdi: Percent,
    pub bdi_mode: ApplyMode,
    pub discount: Percent,
    /// Registrado e exibido; nenhuma fórmula de juros é aplicada (decisão 0015, P12).
    pub equipment_interest: Option<Percent>,
    pub reference_salary: Option<Money>,
    pub hours_per_month: Option<Quantity>,
}

impl PriceParameters {
    pub fn validate(&self) -> Result<(), CompositionError> {
        bounded(self.discount, "100", CompositionError::Discount)?;
        bounded(self.bdi, "1000", CompositionError::Bdi)?;
        if let Some(c) = self.charges {
            bounded(c, "1000", CompositionError::Charges)?;
        }
        if self.charges_mode == ApplyMode::Apply && self.charges.is_none() {
            return Err(CompositionError::MissingCharges);
        }
        if let Some(i) = self.equipment_interest {
            bounded(i, "1000", CompositionError::EquipmentInterest)?;
        }
        if self
            .reference_salary
            .is_some_and(|s| s.value().is_negative())
        {
            return Err(CompositionError::Negative);
        }
        if self.hours_per_month.is_some_and(|h| h.value().is_zero()) {
            return Err(CompositionError::HoursPerMonth);
        }
        Ok(())
    }

    /// Custo horário de referência = salário ÷ horas por mês, só para exibição.
    pub fn reference_hourly(&self) -> Option<ExactDecimal> {
        let (s, h) = (self.reference_salary?, self.hours_per_month?);
        s.value().divide_rounded(h.value(), LINE_SCALE).ok()
    }

    fn charges_factor(&self) -> Result<Option<ExactDecimal>, CompositionError> {
        match (self.charges_mode, self.charges) {
            (ApplyMode::Apply, Some(c)) => Ok(Some(
                ExactDecimal::ONE.checked_add(c.value().checked_div_exact(hundred())?)?,
            )),
            (ApplyMode::Apply, None) => Err(CompositionError::MissingCharges),
            _ => Ok(None),
        }
    }
}

/// Conversão registrada no catálogo (issue 16): 1 `to` = `factor` `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub from: MeasureUnit,
    pub to: MeasureUnit,
    pub factor: Factor,
}

/// Valor da linha: quantidade × preço do item, com a quantidade levada à unidade do item
/// pela conversão explícita. Produto e quociente exatos, arredondados uma só vez a 10
/// casas (decisão 0015, P23): a conversão não é arredondada antes do preço.
pub fn priced_in_item_unit(
    position: u32,
    quantity: ExactDecimal,
    price: ExactDecimal,
    line: MeasureUnit,
    item: MeasureUnit,
    conversion: Option<Conversion>,
) -> Result<(ExactDecimal, Option<String>), CompositionError> {
    if line == item {
        return Ok((quantity.checked_mul_rounded(price, LINE_SCALE)?, None));
    }
    let mismatch = || CompositionError::UnitMismatch {
        position,
        line: line.to_string(),
        item: item.to_string(),
    };
    let c = conversion.ok_or_else(mismatch)?;
    let factor = c.factor.value();
    if c.from == item && c.to == line {
        // 1 unidade da linha = fator unidades do item.
        let q = quantity.checked_mul(factor)?;
        Ok((
            q.checked_mul_rounded(price, LINE_SCALE)?,
            Some(format!("1 {line} = {} {item}", c.factor)),
        ))
    } else if c.from == line && c.to == item {
        // 1 unidade do item = fator unidades da linha.
        let amount = quantity.checked_mul(price)?;
        Ok((
            amount.divide_rounded(factor, LINE_SCALE)?,
            Some(format!("1 {item} = {} {line}", c.factor)),
        ))
    } else {
        Err(mismatch())
    }
}

/// Base de uma incidência.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum IncidenceBase {
    Position(u32),
    Category(ComponentCategory),
}

/// Distância de transporte: km, ou m com a conversão para km confirmada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distance {
    Kilometres(Quantity),
    Metres { value: Quantity, confirmed: bool },
}

impl Distance {
    pub fn kilometres(self) -> Result<(ExactDecimal, Option<String>), CompositionError> {
        match self {
            Distance::Kilometres(v) => Ok((v.value(), None)),
            Distance::Metres {
                value,
                confirmed: true,
            } => {
                let km = value
                    .value()
                    .checked_div_exact(ExactDecimal::from_str("1000").expect("constante"))?;
                Ok((km, Some(format!("{} m = {km} km", value))))
            }
            Distance::Metres { .. } => Err(CompositionError::DistanceUnit),
        }
    }
}

/// O que a linha é, já com os preços resolvidos pela edição escolhida.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Item de catálogo: coeficiente na unidade da linha × preço na unidade do item.
    Item {
        coefficient: Coefficient,
        line_unit: MeasureUnit,
        item_unit: MeasureUnit,
        conversion: Option<Conversion>,
        price: Option<UnitPrice>,
        equipment_use: Option<EquipmentUse>,
    },
    /// Integrante da equipe (mão de obra ou equipamento por hora): quantidade × custo
    /// horário ÷ produtividade da composição.
    Crew {
        quantity: Coefficient,
        price: Option<UnitPrice>,
    },
    /// Outra composição publicada, pelo custo direto da revisão fixada.
    Child {
        coefficient: Coefficient,
        code: String,
        direct_cost: UnitPrice,
        basis: PriceBasis,
    },
    /// Fórmula de transporte do Canteiro 360: massa (t) × distância (km) × preço por t·km.
    Transport {
        mass: Quantity,
        distance: Distance,
        price: Option<UnitPrice>,
    },
    Incidence {
        rate: Percent,
        bases: Vec<IncidenceBase>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub position: u32,
    pub label: String,
    pub category: ComponentCategory,
    pub kind: LineKind,
}

/// Como o custo da composição é obtido (ORC14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CostMode {
    Formula,
    Informed { cost: UnitPrice, basis: PriceBasis },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositionInput {
    pub mode: CostMode,
    pub productivity: Option<Quantity>,
    pub lines: Vec<Line>,
}

/// Linha calculada da memória.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryLine {
    pub position: u32,
    pub label: String,
    pub category: ComponentCategory,
    /// Como o valor foi obtido, em português.
    pub formula: String,
    /// Conversão de unidade aplicada, quando houve.
    pub conversion: Option<String>,
    /// `None` quando a linha é só apoio (custo informado).
    pub value: Option<ExactDecimal>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryTotal {
    pub category: ComponentCategory,
    pub total: ExactDecimal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostMemory {
    pub policy: String,
    pub informed: bool,
    pub basis: PriceBasis,
    pub lines: Vec<MemoryLine>,
    pub categories: Vec<CategoryTotal>,
    pub direct_cost: UnitPrice,
}

fn missing(position: u32, price: Option<UnitPrice>) -> Result<UnitPrice, CompositionError> {
    price.ok_or(CompositionError::MissingPrice { position })
}

fn round(value: ExactDecimal) -> Result<ExactDecimal, CompositionError> {
    Ok(value.round_away(LINE_SCALE)?)
}

/// Confere estrutura e bases sem calcular (também usado no rascunho).
pub fn validate_lines(lines: &[Line]) -> Result<Vec<usize>, CompositionError> {
    if lines.len() > MAX_LINES {
        return Err(CompositionError::TooLarge);
    }
    incidence_order(lines)
}

/// Ordem de cálculo: linhas comuns primeiro, incidências em ordem topológica (empate pela
/// posição). Recusa base com a própria linha, categoria de incidências, posição inexistente
/// e ciclo entre incidências.
pub fn incidence_order(lines: &[Line]) -> Result<Vec<usize>, CompositionError> {
    let mut by_position: BTreeMap<u32, usize> = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        let incidence = matches!(line.kind, LineKind::Incidence { .. });
        if incidence != (line.category == ComponentCategory::Incidence) {
            return Err(CompositionError::CategoryMismatch {
                position: line.position,
            });
        }
        if line.position == 0 || by_position.insert(line.position, i).is_some() {
            return Err(CompositionError::DuplicatePosition {
                position: line.position,
            });
        }
    }
    let mut deps: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for line in lines {
        let LineKind::Incidence { rate, bases } = &line.kind else {
            continue;
        };
        bounded(*rate, "1000", CompositionError::IncidenceRate)?;
        if bases.is_empty() {
            return Err(CompositionError::EmptyIncidenceBase {
                position: line.position,
            });
        }
        let mut own = BTreeSet::new();
        for base in bases {
            match base {
                IncidenceBase::Position(p) if *p == line.position => {
                    return Err(CompositionError::IncidenceSelfBase {
                        position: line.position,
                    });
                }
                IncidenceBase::Category(ComponentCategory::Incidence) => {
                    return Err(CompositionError::IncidenceSelfBase {
                        position: line.position,
                    });
                }
                IncidenceBase::Position(p) => {
                    let Some(i) = by_position.get(p) else {
                        return Err(CompositionError::MissingBase {
                            position: line.position,
                            base: *p,
                        });
                    };
                    if matches!(lines[*i].kind, LineKind::Incidence { .. }) {
                        own.insert(*p);
                    }
                }
                IncidenceBase::Category(_) => {}
            }
        }
        deps.insert(line.position, own);
    }
    let mut order: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !matches!(l.kind, LineKind::Incidence { .. }))
        .map(|(i, _)| i)
        .collect();
    // Kahn: incidências sem dependência pendente, pela menor posição.
    let mut pending = deps.clone();
    while !pending.is_empty() {
        let ready = pending.iter().find(|(_, d)| d.is_empty()).map(|(p, _)| *p);
        let Some(p) = ready else {
            return Err(CompositionError::IncidenceCycle {
                path: incidence_cycle(&pending, lines),
            });
        };
        pending.remove(&p);
        for d in pending.values_mut() {
            d.remove(&p);
        }
        order.push(by_position[&p]);
    }
    Ok(order)
}

fn incidence_cycle(remaining: &BTreeMap<u32, BTreeSet<u32>>, lines: &[Line]) -> Vec<String> {
    let label = |p: u32| {
        lines
            .iter()
            .find(|l| l.position == p)
            .map(|l| format!("{} ({})", l.position, l.label))
            .unwrap_or_else(|| p.to_string())
    };
    // Depois do Kahn, toda incidência que sobrou depende de outra que sobrou: seguir a
    // menor dependência pendente sempre fecha um ciclo, que é cortado no primeiro nó
    // repetido.
    let Some(start) = remaining.keys().next().copied() else {
        return vec![];
    };
    let mut path = vec![start];
    let mut current = start;
    loop {
        let Some(next) = remaining
            .get(&current)
            .and_then(|d| d.iter().find(|n| remaining.contains_key(n)).copied())
        else {
            return vec![];
        };
        if let Some(i) = path.iter().position(|p| *p == next) {
            let mut cycle = path.split_off(i);
            cycle.push(next);
            return cycle.into_iter().map(label).collect();
        }
        path.push(next);
        current = next;
    }
}

/// Custo direto e memória da composição. Com custo informado, a fórmula não é executada:
/// as linhas aparecem como apoio, sem valor.
pub fn compute(
    input: &CompositionInput,
    params: &PriceParameters,
) -> Result<CostMemory, CompositionError> {
    params.validate()?;
    let order = validate_lines(&input.lines)?;
    if let CostMode::Informed { cost, basis } = &input.mode {
        return Ok(CostMemory {
            policy: PRICING_POLICY.into(),
            informed: true,
            basis: *basis,
            lines: input
                .lines
                .iter()
                .map(|l| MemoryLine {
                    position: l.position,
                    label: l.label.clone(),
                    category: l.category,
                    formula: "Apoio: não somado ao custo informado".into(),
                    conversion: None,
                    value: None,
                })
                .collect(),
            categories: vec![],
            direct_cost: *cost,
        });
    }
    if input.lines.is_empty() {
        return Err(CompositionError::Empty);
    }
    let charges = params.charges_factor()?;
    let mut values: BTreeMap<u32, (ComponentCategory, ExactDecimal)> = BTreeMap::new();
    let mut memory: BTreeMap<u32, MemoryLine> = BTreeMap::new();
    for i in order {
        let line = &input.lines[i];
        let (value, formula, conversion) = line_value(line, input, params, charges, &values)?;
        values.insert(line.position, (line.category, value));
        memory.insert(
            line.position,
            MemoryLine {
                position: line.position,
                label: line.label.clone(),
                category: line.category,
                formula,
                conversion,
                value: Some(value),
            },
        );
    }
    let mut total = ExactDecimal::ZERO;
    let mut categories: BTreeMap<ComponentCategory, ExactDecimal> = BTreeMap::new();
    for (category, value) in values.values() {
        total = total.checked_add(*value)?;
        let entry = categories.entry(*category).or_insert(ExactDecimal::ZERO);
        *entry = entry.checked_add(*value)?;
    }
    Ok(CostMemory {
        policy: PRICING_POLICY.into(),
        informed: false,
        basis: PriceBasis::DirectCost,
        lines: memory.into_values().collect(),
        categories: categories
            .into_iter()
            .map(|(category, total)| CategoryTotal { category, total })
            .collect(),
        direct_cost: UnitPrice::new(total.round_away(6)?)?,
    })
}

type LineResult = (ExactDecimal, String, Option<String>);

fn with_charges(
    category: ComponentCategory,
    value: ExactDecimal,
    charges: Option<ExactDecimal>,
    params: &PriceParameters,
) -> Result<(ExactDecimal, String), CompositionError> {
    match (category, charges) {
        (ComponentCategory::Labor, Some(f)) => Ok((
            round(value.checked_mul_rounded(f, LINE_SCALE)?)?,
            format!(
                " × (1 + encargos {}%)",
                params.charges.map(|c| c.to_string()).unwrap_or_default()
            ),
        )),
        (ComponentCategory::Labor, None) => Ok((value, " (encargos já incorporados)".into())),
        _ => Ok((value, String::new())),
    }
}

fn line_value(
    line: &Line,
    input: &CompositionInput,
    params: &PriceParameters,
    charges: Option<ExactDecimal>,
    values: &BTreeMap<u32, (ComponentCategory, ExactDecimal)>,
) -> Result<LineResult, CompositionError> {
    let p = line.position;
    match &line.kind {
        LineKind::Item {
            coefficient,
            line_unit,
            item_unit,
            conversion,
            price,
            equipment_use,
        } => {
            let price = missing(p, *price)?;
            let (base, conv) = priced_in_item_unit(
                p,
                coefficient.value(),
                price.value(),
                *line_unit,
                *item_unit,
                *conversion,
            )?;
            let (value, extra) = with_charges(line.category, base, charges, params)?;
            let usage = equipment_use
                .map(|u| format!(" ({})", u.label().to_lowercase()))
                .unwrap_or_default();
            Ok((
                value,
                format!("{coefficient} {line_unit} × {price} por {item_unit}{extra}{usage}"),
                conv,
            ))
        }
        LineKind::Crew { quantity, price } => {
            let price = missing(p, *price)?;
            let productivity = input
                .productivity
                .filter(|v| !v.value().is_zero())
                .ok_or(CompositionError::MissingProductivity)?;
            let hourly = quantity
                .value()
                .checked_mul_rounded(price.value(), LINE_SCALE)?;
            let (hourly, extra) = with_charges(line.category, hourly, charges, params)?;
            let value = hourly.divide_rounded(productivity.value(), LINE_SCALE)?;
            Ok((
                value,
                format!("{quantity} × {price} por h{extra} ÷ produtividade {productivity} por h"),
                None,
            ))
        }
        LineKind::Child {
            coefficient,
            code,
            direct_cost,
            basis,
        } => {
            if *basis == PriceBasis::SellingPrice {
                return Err(CompositionError::SellingPriceNeedsClassification {
                    code: code.clone(),
                });
            }
            let value = coefficient
                .value()
                .checked_mul_rounded(direct_cost.value(), LINE_SCALE)?;
            Ok((
                value,
                format!("{coefficient} × custo direto {direct_cost} da composição {code}"),
                None,
            ))
        }
        LineKind::Transport {
            mass,
            distance,
            price,
        } => {
            let price = missing(p, *price)?;
            let (km, conv) = distance.kilometres()?;
            // Produto exato, um só arredondamento (decisão 0015, P23).
            let moment = mass.value().checked_mul(km)?;
            let value = moment.checked_mul_rounded(price.value(), LINE_SCALE)?;
            Ok((
                value,
                format!("{mass} t × {km} km × {price} por t·km (fórmula do Canteiro 360)"),
                conv,
            ))
        }
        LineKind::Incidence { rate, bases } => {
            let mut base = ExactDecimal::ZERO;
            for (position, (category, value)) in values {
                let selected = bases.iter().any(|b| match b {
                    IncidenceBase::Position(x) => x == position,
                    IncidenceBase::Category(c) => {
                        c == category && *category != ComponentCategory::Incidence
                    }
                });
                if selected {
                    base = base.checked_add(*value)?;
                }
            }
            let value =
                base.checked_mul_rounded(rate.value().checked_div_exact(hundred())?, LINE_SCALE)?;
            let names: Vec<String> = bases
                .iter()
                .map(|b| match b {
                    IncidenceBase::Position(x) => format!("componente {x}"),
                    IncidenceBase::Category(c) => c.label().to_lowercase(),
                })
                .collect();
            Ok((
                value,
                format!("{rate}% sobre {} (base {base})", names.join(", ")),
                None,
            ))
        }
    }
}

/// Preço de venda do serviço.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicePrice {
    pub direct_cost: UnitPrice,
    pub bdi_applied: bool,
    /// Parcela do BDI (custo × BDI, em 6 casas) e do desconto, só para exibição.
    pub bdi_amount: ExactDecimal,
    pub discount_amount: ExactDecimal,
    pub unit_price: UnitPrice,
    /// Desconto de 100%: item gratuito identificado, nunca confundido com preço ausente.
    pub free: bool,
    pub note: String,
}

/// BDI e desconto aplicados uma única vez. Base em preço de venda não recebe BDI
/// (calculos.md §3: "não reaplicar BDI sobre esse preço"), mas recebe o desconto do
/// conjunto, e desconto de 100% marca gratuito nos dois casos (decisão 0015, P20).
pub fn price_service(
    direct_cost: UnitPrice,
    basis: PriceBasis,
    params: &PriceParameters,
) -> Result<ServicePrice, CompositionError> {
    params.validate()?;
    let zero = Percent::new(ExactDecimal::ZERO)?;
    let selling = basis == PriceBasis::SellingPrice;
    let apply = params.bdi_mode == ApplyMode::Apply && !selling;
    let bdi = if apply { params.bdi } else { zero };
    let gross = negotiated_unit_price(direct_cost, bdi, zero)?;
    let unit_price = negotiated_unit_price(direct_cost, bdi, params.discount)?;
    let free = params.discount.value() == hundred();
    Ok(ServicePrice {
        direct_cost,
        bdi_applied: apply,
        bdi_amount: gross.value().checked_sub(direct_cost.value())?,
        discount_amount: gross.value().checked_sub(unit_price.value())?,
        unit_price,
        free,
        note: match (selling, apply, free) {
            (_, _, true) => "Desconto de 100%: item gratuito.".into(),
            (true, _, false) => format!(
                "Valor informado como preço de venda: o BDI já está incorporado e não foi aplicado de novo; o desconto de {}% foi aplicado.",
                params.discount
            ),
            (false, true, false) => format!(
                "PU = custo × (1 + BDI {}%) × (1 − desconto {}%), arredondado a 6 casas.",
                params.bdi, params.discount
            ),
            (false, false, false) => format!(
                "BDI já incorporado na fonte: só o desconto de {}% foi aplicado.",
                params.discount
            ),
        },
    })
}

/// Grafo de composições da empresa: identificador → (código, filhos).
pub type Graph<Id> = BTreeMap<Id, (String, Vec<Id>)>;

/// Confere que o grafo, com os novos filhos de `changed`, não tem ciclo nem passa do
/// limite de níveis. O caminho do ciclo começa e termina em `changed`, pelos códigos, em
/// ordem determinística (filhos pelo código).
pub fn check_graph<Id: Ord + Copy>(
    graph: &Graph<Id>,
    changed: Id,
    code: &str,
    children: &[Id],
) -> Result<(), CompositionError> {
    let mut g = graph.clone();
    g.insert(changed, (code.to_owned(), children.to_vec()));
    let name = |id: &Id| g.get(id).map(|(c, _)| c.clone()).unwrap_or_default();
    // Busca em profundidade de `changed` até ele mesmo.
    let mut sorted: Vec<Id> = children.to_vec();
    sorted.sort_by_key(|c| name(c));
    sorted.dedup();
    let mut stack: Vec<(Id, Vec<Id>)> = vec![];
    let mut visited = BTreeSet::new();
    for start in sorted {
        stack.push((start, vec![changed, start]));
        while let Some((node, path)) = stack.pop() {
            if node == changed {
                return Err(CompositionError::Cycle {
                    path: path.iter().map(name).collect(),
                });
            }
            if !visited.insert(node) {
                continue;
            }
            let mut next: Vec<Id> = g.get(&node).map(|(_, c)| c.clone()).unwrap_or_default();
            next.sort_by_key(|c| std::cmp::Reverse(name(c)));
            for n in next {
                let mut p = path.clone();
                p.push(n);
                stack.push((n, p));
            }
        }
    }
    // Sem ciclo: o maior caminho do grafo inteiro não passa do limite.
    let mut depth: BTreeMap<Id, usize> = BTreeMap::new();
    fn longest<Id: Ord + Copy>(
        g: &Graph<Id>,
        id: Id,
        memo: &mut BTreeMap<Id, usize>,
        guard: usize,
    ) -> usize {
        if let Some(d) = memo.get(&id) {
            return *d;
        }
        if guard > MAX_DEPTH + 1 {
            return guard;
        }
        let d = 1 + g
            .get(&id)
            .map(|(_, c)| {
                c.iter()
                    .map(|x| longest(g, *x, memo, guard + 1))
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        memo.insert(id, d);
        d
    }
    for id in g.keys().copied().collect::<Vec<_>>() {
        if longest(&g, id, &mut depth, 0) > MAX_DEPTH {
            return Err(CompositionError::TooDeep);
        }
    }
    Ok(())
}

/// Composições que dependem, direta ou indiretamente, de `id` (grafo reverso). Só elas
/// precisam de recálculo quando `id` muda (ORC16).
pub fn dependents<Id: Ord + Copy>(graph: &Graph<Id>, id: Id) -> BTreeSet<Id> {
    let mut out = BTreeSet::new();
    let mut frontier = vec![id];
    while let Some(current) = frontier.pop() {
        for (parent, (_, children)) in graph {
            if children.contains(&current) && out.insert(*parent) {
                frontier.push(*parent);
            }
        }
    }
    out.remove(&id);
    out
}

/// Diferença de um campo de preço entre dois conjuntos de parâmetros.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceDiff {
    pub field: String,
    pub before: ExactDecimal,
    pub after: ExactDecimal,
    pub difference: ExactDecimal,
}

pub fn price_diff(a: &ServicePrice, b: &ServicePrice) -> Result<Vec<PriceDiff>, CompositionError> {
    let fields = [
        ("Custo direto", a.direct_cost.value(), b.direct_cost.value()),
        ("BDI", a.bdi_amount, b.bdi_amount),
        ("Desconto", a.discount_amount, b.discount_amount),
        ("Preço unitário", a.unit_price.value(), b.unit_price.value()),
    ];
    fields
        .into_iter()
        .map(|(field, before, after)| {
            Ok(PriceDiff {
                field: field.to_owned(),
                before,
                after,
                difference: after.checked_sub(before)?,
            })
        })
        .collect()
}

impl fmt::Display for IncidenceBase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IncidenceBase::Position(p) => write!(f, "componente {p}"),
            IncidenceBase::Category(c) => f.write_str(&c.label().to_lowercase()),
        }
    }
}
