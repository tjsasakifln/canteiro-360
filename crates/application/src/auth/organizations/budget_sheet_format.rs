//! Formato `C360-ORCAMENTO-1` da planilha orçamentária (issue 19; decisão 0017).
//!
//! Funções puras: reconhecer o cabeçalho, interpretar cada célula com a convenção
//! numérica escolhida, montar a hierarquia pelo número do item, casar com a revisão de
//! destino e montar a tabela de exportação. Nada aqui grava, e nenhuma fórmula é avaliada:
//! a célula com fórmula vale só pelo valor guardado no arquivo, com aviso, e fórmula que
//! aponta para outro arquivo é rejeitada.
use canteiro_contracts::catalogs::NumericConvention;
use canteiro_contracts::forms::{DecimalKind, format_decimal_pt_br, parse_decimal_pt_br};
use canteiro_domain::budget::{self as rules, NodeKind};
use canteiro_domain::decimal::{ExactDecimal, Quantity, UnitPrice};
use canteiro_domain::units::MeasureUnit;
use canteiro_spreadsheet::{Cell, Row, column_name, significant_digits};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use uuid::Uuid;

pub(crate) const FORMAT: &str = "C360-ORCAMENTO-1";
pub(crate) const DATA_SHEET: &str = "Orçamento";
pub(crate) const META_SHEET: &str = "Metadados";

/// Campos do formato, na ordem das colunas da exportação.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Field {
    Item,
    Level,
    Code,
    Description,
    Unit,
    Quantity,
    UnitPrice,
    Total,
    ServiceGroup,
    Origin,
    Id,
}

impl Field {
    pub(crate) const ALL: [Self; 11] = [
        Self::Item,
        Self::Level,
        Self::Code,
        Self::Description,
        Self::Unit,
        Self::Quantity,
        Self::UnitPrice,
        Self::Total,
        Self::ServiceGroup,
        Self::Origin,
        Self::Id,
    ];
    /// Cabeçalho da exportação oficial.
    pub(crate) const fn header(self) -> &'static str {
        match self {
            Self::Item => "Item",
            Self::Level => "Nível",
            Self::Code => "Código",
            Self::Description => "Descrição",
            Self::Unit => "Unidade",
            Self::Quantity => "Quantidade",
            Self::UnitPrice => "Preço unitário (R$)",
            Self::Total => "Total (R$)",
            Self::ServiceGroup => "Grupo de serviço",
            Self::Origin => "Origem",
            Self::Id => "ID Canteiro",
        }
    }
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Level => "level",
            Self::Code => "code",
            Self::Description => "description",
            Self::Unit => "unit",
            Self::Quantity => "quantity",
            Self::UnitPrice => "unit_price",
            Self::Total => "total",
            Self::ServiceGroup => "service_group",
            Self::Origin => "origin",
            Self::Id => "id",
        }
    }
    pub(crate) fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == key)
    }
    fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Item => &["item", "numero", "n", "no", "numero do item"],
            Self::Level => &["nivel", "tipo", "tipo de linha"],
            Self::Code => &["codigo", "cod", "codigo do servico"],
            Self::Description => &[
                "descricao",
                "descricao do servico",
                "servico",
                "discriminacao",
            ],
            Self::Unit => &["unidade", "un", "und", "unid"],
            Self::Quantity => &["quantidade", "qtd", "qtde", "quant"],
            Self::UnitPrice => &[
                "preco unitario",
                "preco unitario r$",
                "pu",
                "valor unitario",
                "custo unitario",
            ],
            Self::Total => &["total", "total r$", "valor total", "preco total"],
            Self::ServiceGroup => &["grupo de servico", "grupo"],
            Self::Origin => &["origem", "origem do preco"],
            Self::Id => &["id canteiro", "id"],
        }
    }
}

pub(crate) type Mapping = BTreeMap<Field, usize>;

/// Campos sem os quais nenhuma linha é lida.
pub(crate) const REQUIRED: [Field; 3] = [Field::Item, Field::Level, Field::Description];
/// Campos que toda linha de serviço precisa.
pub(crate) const SERVICE_REQUIRED: [Field; 4] =
    [Field::Code, Field::Unit, Field::Quantity, Field::UnitPrice];

fn fold(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' => 'e',
            'í' | 'î' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' => 'o',
            'ú' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'º' | '°' => 'o',
            c => c,
        };
        if c.is_alphanumeric() || c == ' ' || c == '$' {
            out.push(c);
        } else if c == '(' || c == ')' || c == '.' || c == ':' {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Texto da célula para o reconhecimento do cabeçalho e para colunas de texto.
pub(crate) fn plain(cell: &Cell) -> String {
    match cell {
        Cell::Text(t) => t.clone(),
        Cell::Number(n) => n.clone(),
        Cell::Bool(b) => if *b { "VERDADEIRO" } else { "FALSO" }.into(),
        Cell::Error(e) => e.clone(),
        Cell::Formula {
            cached: Some(c), ..
        } => plain(c),
        _ => String::new(),
    }
}

/// Linhas de metadados (`#chave;valor`) no início do CSV ficam de fora dos dados.
pub(crate) fn is_meta(row: &Row) -> bool {
    row.cells
        .first()
        .is_some_and(|c| matches!(c, Cell::Text(t) if t.starts_with('#')))
}

/// Procura o cabeçalho nas 20 primeiras linhas: a primeira com ao menos três campos
/// reconhecidos. Devolve o índice da linha, o mapa e os títulos das colunas.
pub(crate) fn find_header(rows: &[Row]) -> Option<(usize, Mapping, Vec<String>)> {
    for (index, row) in rows.iter().enumerate().take(20) {
        if is_meta(row) {
            continue;
        }
        let titles: Vec<String> = row.cells.iter().map(plain).collect();
        let mut mapping = Mapping::new();
        for (column, title) in titles.iter().enumerate() {
            let folded = fold(title);
            if folded.is_empty() {
                continue;
            }
            if let Some(field) = Field::ALL
                .into_iter()
                .find(|f| f.aliases().contains(&folded.as_str()))
            {
                mapping.entry(field).or_insert(column);
            }
        }
        if mapping.len() >= 3 {
            return Some((index, mapping, titles));
        }
    }
    None
}

pub(crate) fn missing(mapping: &Mapping) -> Vec<Field> {
    REQUIRED
        .into_iter()
        .filter(|f| !mapping.contains_key(f))
        .collect()
}

/// Nível de uma linha da planilha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Level {
    Group,
    Stage,
    Substage,
    Service,
}

impl Level {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Group => "Grupo",
            Self::Stage => "Etapa",
            Self::Substage => "Subetapa",
            Self::Service => "Serviço",
        }
    }
    fn parse(text: &str) -> Option<Self> {
        match fold(text).as_str() {
            "grupo" => Some(Self::Group),
            "etapa" => Some(Self::Stage),
            "subetapa" => Some(Self::Substage),
            "servico" | "item" => Some(Self::Service),
            _ => None,
        }
    }
    pub(crate) const fn node_kind(self) -> Option<NodeKind> {
        match self {
            Self::Group => Some(NodeKind::Group),
            Self::Stage => Some(NodeKind::Stage),
            Self::Substage => Some(NodeKind::Substage),
            Self::Service => None,
        }
    }
    fn of_node(kind: NodeKind) -> Self {
        match kind {
            NodeKind::Group => Self::Group,
            NodeKind::Stage => Self::Stage,
            NodeKind::Substage => Self::Substage,
        }
    }
}

/// Nível da revisão de destino, com o número exibido na planilha.
#[derive(Clone, Debug)]
pub(crate) struct TargetNode {
    pub id: Uuid,
    pub kind: NodeKind,
    pub parent: Option<Uuid>,
    pub title: String,
    pub group_code: Option<String>,
    pub number: String,
}

#[derive(Clone, Debug)]
pub(crate) struct TargetItem {
    pub id: Uuid,
    pub node: Uuid,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: ExactDecimal,
    pub unit_price: ExactDecimal,
    pub total: ExactDecimal,
    pub origin: String,
    pub number: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Target {
    pub nodes: Vec<TargetNode>,
    pub items: Vec<TargetItem>,
    /// Código do grupo de serviço: identificador e se está ativo.
    pub groups: BTreeMap<String, (Uuid, bool)>,
}

impl Target {
    pub(crate) fn total(&self) -> Result<ExactDecimal, String> {
        self.items.iter().try_fold(ExactDecimal::ZERO, |acc, i| {
            acc.checked_add(i.total).map_err(|_| overflow())
        })
    }
}

fn overflow() -> String {
    "O total passa do limite de cálculo. Divida o orçamento.".into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Insert,
    Update,
    Unchanged,
    Rejected,
}

impl Action {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Unchanged => "unchanged",
            Self::Rejected => "rejected",
        }
    }
}

/// Problema ou aviso de uma célula: referência (`F12`), coluna e motivo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Note {
    pub cell: String,
    pub column: String,
    pub message: String,
}

/// Valores conferidos de uma linha, usados na confirmação sem reler o arquivo.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Payload {
    pub level: Option<Level>,
    /// Linha do arquivo com o nível acima, quando ele também está no arquivo.
    pub parent_line: Option<u32>,
    /// Nível existente da revisão que fica acima desta linha.
    pub parent_node: Option<Uuid>,
    /// Linha ou nível existente casado.
    pub target: Option<Uuid>,
    pub code: String,
    pub text: String,
    pub unit: String,
    pub quantity: String,
    pub unit_price: String,
    pub total: String,
    pub group: Option<Uuid>,
    /// Variação do total da revisão que a linha produz, em texto decimal.
    pub delta: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Change {
    pub field: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub line: u32,
    pub item: String,
    pub action: Action,
    pub issues: Vec<Note>,
    pub warnings: Vec<Note>,
    pub changes: Vec<Change>,
    pub payload: Payload,
}

#[derive(Clone, Debug)]
pub(crate) struct Analysis {
    pub lines: Vec<Line>,
    /// Serviços e níveis da revisão que não aparecem no arquivo (continuam como estão).
    pub absent: usize,
}

/// Falha que impede ler o arquivo como um todo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileProblem {
    NoRows,
    TooMany,
}

/// Número de item: segmentos de 1 a 9999, sem zero à esquerda, até 4 níveis.
fn item_segments(text: &str) -> Option<Vec<u32>> {
    let text = text.trim().trim_end_matches('.');
    if text.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for part in text.split('.') {
        if part.is_empty()
            || part.len() > 4
            || part.starts_with('0')
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        out.push(part.parse().ok()?);
    }
    (out.len() <= 4).then_some(out)
}

fn join(segments: &[u32]) -> String {
    segments
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// Converte o texto de um número de planilha (`1234.56`, `1.5E-7`) em decimal exato.
/// O texto passa antes pela forma que uma planilha grava (até 30 dígitos inteiros e 30
/// decimais, expoente de até 3 dígitos): célula guardada antes da correção do leitor
/// também é conferida aqui, e o resultado nunca passa de pouco mais de 100 caracteres.
fn from_sheet_number(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if !canteiro_spreadsheet::valid_sheet_number(raw) {
        return Err(not_number(raw));
    }
    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i64>().map_err(|_| not_number(raw))?),
        None => (raw, 0),
    };
    if exponent.unsigned_abs() > 40 {
        return Err(not_number(raw));
    }
    let negative = mantissa.starts_with('-');
    let mantissa = mantissa.trim_start_matches(['-', '+']);
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{int}{frac}");
    // Posição da vírgula decimal: de -40 a 70, sem estouro.
    let point = int.len() as i64 + exponent;
    let text = if point <= 0 {
        format!("0.{}{}", "0".repeat(point.unsigned_abs() as usize), digits)
    } else if point as usize >= digits.len() {
        format!("{digits}{}", "0".repeat(point as usize - digits.len()))
    } else {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    };
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    let text = text.trim_start_matches('0');
    let text = if text.is_empty() || text.starts_with('.') {
        format!("0{text}")
    } else {
        text.to_owned()
    };
    Ok(if negative { format!("-{text}") } else { text })
}

fn not_number(raw: &str) -> String {
    format!("{} não é um número.", quoted(raw))
}

fn quoted(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(40)
        .collect();
    if text.chars().count() > 40 {
        format!("\"{clean}…\"")
    } else {
        format!("\"{clean}\"")
    }
}

/// Valor de célula pronto para conferir.
enum Value {
    Empty,
    Text(String),
    Number(String),
}

/// Lê a célula: fórmula com vínculo externo ou sem valor guardado é rejeitada; fórmula
/// interna vale pelo valor guardado, com aviso. Nada é avaliado.
fn value(cell: Option<&Cell>, issue: &mut Option<String>, warning: &mut Option<String>) -> Value {
    match cell {
        None | Some(Cell::Empty) => Value::Empty,
        Some(Cell::Text(t)) if t.trim().is_empty() => Value::Empty,
        Some(Cell::Text(t)) => Value::Text(t.trim().to_owned()),
        Some(Cell::Number(n)) => Value::Number(n.clone()),
        Some(Cell::Bool(_)) => {
            *issue = Some("valor verdadeiro ou falso não é aceito aqui.".into());
            Value::Empty
        }
        Some(Cell::Error(e)) => {
            *issue = Some(format!(
                "a célula tem o erro {} da planilha. Corrija no arquivo.",
                quoted(e)
            ));
            Value::Empty
        }
        Some(Cell::Formula { external: true, .. }) => {
            *issue = Some(
                "fórmula com vínculo a outro arquivo, ou num arquivo que tem vínculos com outros arquivos, não é aceita. Cole somente o valor.".into(),
            );
            Value::Empty
        }
        Some(Cell::Formula { cached: None, .. }) => {
            *issue = Some("fórmula sem valor guardado no arquivo. Cole somente o valor.".into());
            Value::Empty
        }
        Some(Cell::Formula {
            cached: Some(c), ..
        }) => {
            *warning = Some(
                "valor calculado por fórmula do próprio arquivo; a fórmula não foi executada aqui. Confira o valor.".into(),
            );
            value(Some(c), issue, warning)
        }
    }
}

/// Decimal com a convenção escolhida. Célula numérica do XLSX independe da convenção.
#[cfg(test)]
fn decimal(
    v: &Value,
    convention: NumericConvention,
    kind: DecimalKind,
) -> Result<Option<ExactDecimal>, String> {
    decimal_in(v, convention, kind, false)
}

/// Texto de reserva da exportação em XLSX: número de mais de 15 dígitos significativos
/// gravado como texto no formato brasileiro sem milhar (`12345678901,123456`). Com uma
/// vírgula só e mais de 3 dígitos antes dela, não se confunde com milhar americano.
fn export_fallback(text: &str) -> bool {
    text.split_once(',').is_some_and(|(int, frac)| {
        int.len() > 3
            && !frac.is_empty()
            && int.bytes().all(|b| b.is_ascii_digit())
            && frac.bytes().all(|b| b.is_ascii_digit())
            && significant_digits(&format!("{int}.{frac}")) > 15
    })
}

/// Decimal com a convenção escolhida; no XLSX, o texto de reserva da exportação vale
/// nas duas convenções.
fn decimal_in(
    v: &Value,
    convention: NumericConvention,
    kind: DecimalKind,
    xlsx: bool,
) -> Result<Option<ExactDecimal>, String> {
    let convention = match v {
        Value::Text(t) if xlsx && export_fallback(t) => NumericConvention::PtBr,
        _ => convention,
    };
    let scale = if kind == DecimalKind::Money { 2 } else { 6 };
    let canonical = match v {
        Value::Empty => return Ok(None),
        Value::Number(raw) => {
            let canonical = from_sheet_number(raw)?;
            if significant_digits(&canonical) > 15 {
                return Err(format!(
                    "{} tem mais dígitos do que a planilha guarda com exatidão. Informe o valor como texto.",
                    quoted(raw)
                ));
            }
            canonical
        }
        Value::Text(t) => match convention {
            NumericConvention::PtBr => parse_decimal_pt_br(t, kind)
                .map(|p| p.canonical)
                .map_err(|e| format!("{}: {}", quoted(t), e.message))?,
            NumericConvention::Canonical => {
                let body = t.strip_prefix('-').unwrap_or(t);
                let (int, frac) = body.split_once('.').unwrap_or((body, ""));
                if t.contains(',')
                    || int.is_empty()
                    || !int.bytes().all(|b| b.is_ascii_digit())
                    || !frac.bytes().all(|b| b.is_ascii_digit())
                    || (body.contains('.') && frac.is_empty())
                {
                    return Err(format!(
                        "{} não está no formato com ponto decimal, como 1234.56, sem separador de milhar.",
                        quoted(t)
                    ));
                }
                t.clone()
            }
        },
    };
    let value = ExactDecimal::from_str(&canonical).map_err(|_| not_number(&canonical))?;
    if value.is_negative() {
        return Err("valor negativo não é aceito.".into());
    }
    if value.scale() > scale && value.truncate(scale).map_err(|e| e.to_string())? != value {
        return Err(format!(
            "{} tem mais de {scale} casas decimais e não foi arredondado.",
            quoted(&canonical)
        ));
    }
    Ok(Some(value))
}

fn canonical(value: ExactDecimal) -> String {
    value.as_decimal().normalize().to_string()
}

fn money(value: ExactDecimal) -> String {
    value.fixed_text(2).unwrap_or_else(|_| canonical(value))
}

/// Valor da coluna Total, que é informativa: lido sem escala nem limite de dígitos, só
/// para comparar com o calculado. O que não for número fica sem valor.
fn informative_total(v: &Value, convention: NumericConvention) -> Option<ExactDecimal> {
    let text = match v {
        Value::Empty => return None,
        Value::Number(raw) => from_sheet_number(raw).ok()?,
        Value::Text(t) => {
            let t = t.trim();
            let t = t.strip_prefix("R$").unwrap_or(t).trim();
            if t.len() > 60 {
                return None;
            }
            match convention {
                NumericConvention::PtBr if t.contains(',') => t.replace('.', "").replace(',', "."),
                NumericConvention::PtBr if t.contains('.') => return None,
                NumericConvention::Canonical if t.contains(',') => return None,
                _ => t.to_owned(),
            }
        }
    };
    if text.is_empty()
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return None;
    }
    ExactDecimal::from_str(&text).ok()
}

/// Lê, confere e casa as linhas de dados com a revisão de destino.
#[cfg(test)]
pub(crate) fn analyze(
    rows: &[Row],
    header: usize,
    mapping: &Mapping,
    convention: NumericConvention,
    target: &Target,
) -> Result<Analysis, FileProblem> {
    analyze_file(rows, header, mapping, convention, false, target)
}

/// Lê, confere e casa as linhas de dados com a revisão de destino. `xlsx` diz se as
/// linhas vêm de um XLSX, em que o texto de reserva da exportação vale nas duas
/// convenções. Linhas depois do cabeçalho são sempre dados, mesmo começando com `#`.
#[allow(clippy::too_many_lines)]
pub(crate) fn analyze_file(
    rows: &[Row],
    header: usize,
    mapping: &Mapping,
    convention: NumericConvention,
    xlsx: bool,
    target: &Target,
) -> Result<Analysis, FileProblem> {
    target.total().map_err(|_| FileProblem::TooMany)?;
    // Casamento sem busca linear por linha: serviços pelo nível acima e código; níveis
    // pelo tipo, nível acima e título.
    let mut items_by_place: BTreeMap<(Uuid, &str), Vec<&TargetItem>> = BTreeMap::new();
    for i in &target.items {
        items_by_place
            .entry((i.node, i.code.as_str()))
            .or_default()
            .push(i);
    }
    let mut nodes_by_place: BTreeMap<(&str, Option<Uuid>, &str), Vec<&TargetNode>> =
        BTreeMap::new();
    for n in &target.nodes {
        nodes_by_place
            .entry((n.kind.as_str(), n.parent, n.title.as_str()))
            .or_default()
            .push(n);
    }
    let nodes_by_id: BTreeMap<Uuid, &TargetNode> = target.nodes.iter().map(|n| (n.id, n)).collect();
    let items_by_id: BTreeMap<Uuid, &TargetItem> = target.items.iter().map(|i| (i.id, i)).collect();
    let nodes_by_number: BTreeMap<&str, &TargetNode> = target
        .nodes
        .iter()
        .map(|n| (n.number.as_str(), n))
        .collect();
    let mut lines: Vec<Line> = Vec::new();
    // Número do item no arquivo → índice da linha.
    let mut by_number: BTreeMap<String, usize> = BTreeMap::new();
    let mut duplicated: BTreeSet<String> = BTreeSet::new();
    let mut ids_seen: BTreeMap<Uuid, usize> = BTreeMap::new();
    let mut matched_targets: BTreeSet<Uuid> = BTreeSet::new();
    for row in rows.iter().skip(header + 1) {
        if row.cells.iter().all(Cell::is_empty) {
            continue;
        }
        let r = row.number;
        let mut issues: Vec<Note> = Vec::new();
        let mut warnings: Vec<Note> = Vec::new();
        let mut read = |field: Field| -> Value {
            let Some(&column) = mapping.get(&field) else {
                return Value::Empty;
            };
            let (mut issue, mut warning) = (None, None);
            let v = value(row.cells.get(column), &mut issue, &mut warning);
            let note = |message: String| Note {
                cell: format!("{}{r}", column_name(column)),
                column: field.header().into(),
                message,
            };
            if let Some(m) = issue {
                issues.push(note(m));
            }
            if let Some(m) = warning {
                warnings.push(note(m));
            }
            v
        };
        let item_v = read(Field::Item);
        let level_v = read(Field::Level);
        let code_v = read(Field::Code);
        let description_v = read(Field::Description);
        let unit_v = read(Field::Unit);
        let quantity_v = read(Field::Quantity);
        let price_v = read(Field::UnitPrice);
        let total_v = read(Field::Total);
        let group_v = read(Field::ServiceGroup);
        let id_v = read(Field::Id);
        let note = |field: Field, message: String| Note {
            cell: mapping
                .get(&field)
                .map(|c| format!("{}{r}", column_name(*c)))
                .unwrap_or_else(|| format!("linha {r}")),
            column: field.header().into(),
            message,
        };
        let text_of = |v: &Value| match v {
            Value::Empty => String::new(),
            Value::Text(t) | Value::Number(t) => t.clone(),
        };
        let item_text = text_of(&item_v);
        let segments = item_segments(&item_text);
        if segments.is_none() {
            issues.push(note(
                Field::Item,
                if item_text.is_empty() {
                    "informe o número do item, como 1, 1.1 ou 1.1.1.".into()
                } else {
                    format!(
                        "{} não é um número de item válido. Use números separados por ponto, como 1.2.3, sem zero à esquerda.",
                        quoted(&item_text)
                    )
                },
            ));
        }
        let level = Level::parse(&text_of(&level_v));
        if level.is_none() {
            issues.push(note(
                Field::Level,
                "informe o nível: Grupo, Etapa, Subetapa ou Serviço.".into(),
            ));
        }
        let mut payload = Payload {
            level,
            delta: "0".into(),
            ..Payload::default()
        };
        // Hierarquia pelo número do item.
        let number = segments.as_ref().map(|s| join(s)).unwrap_or_default();
        let mut parent_level: Option<Level> = None;
        if let (Some(seg), Some(lv)) = (&segments, level) {
            let depth_ok = match lv {
                Level::Group => seg.len() == 1,
                Level::Stage => seg.len() == 2,
                Level::Substage => seg.len() == 3,
                Level::Service => (3..=4).contains(&seg.len()),
            };
            if !depth_ok {
                issues.push(note(
                    Field::Item,
                    format!(
                        "o número {} não combina com o nível {}. Grupo tem um número (1), etapa dois (1.1), subetapa três (1.1.1) e serviço fica numa etapa ou subetapa (1.1.1 ou 1.1.1.1).",
                        quoted(&number),
                        lv.label()
                    ),
                ));
            } else if seg.len() > 1 {
                let parent_number = join(&seg[..seg.len() - 1]);
                if let Some(&p) = by_number.get(&parent_number) {
                    payload.parent_line = Some(lines[p].line);
                    parent_level = lines[p].payload.level;
                    payload.parent_node = lines[p].payload.target;
                } else if let Some(n) = nodes_by_number.get(parent_number.as_str()) {
                    payload.parent_node = Some(n.id);
                    parent_level = Some(Level::of_node(n.kind));
                } else {
                    issues.push(note(
                        Field::Item,
                        format!(
                            "o nível acima ({}) não aparece antes no arquivo nem existe na revisão.",
                            quoted(&parent_number)
                        ),
                    ));
                }
                let fits = matches!(
                    (lv, parent_level),
                    (Level::Stage, Some(Level::Group))
                        | (Level::Substage, Some(Level::Stage))
                        | (Level::Service, Some(Level::Stage | Level::Substage))
                        | (_, None)
                );
                if !fits {
                    issues.push(note(
                        Field::Level,
                        format!(
                            "{} não fica dentro de {}. Etapa fica em grupo, subetapa em etapa e serviço em etapa ou subetapa.",
                            lv.label(),
                            parent_level.map(Level::label).unwrap_or("")
                        ),
                    ));
                }
            }
        }
        if !number.is_empty() {
            if by_number.contains_key(&number) {
                duplicated.insert(number.clone());
            }
            by_number.insert(number.clone(), lines.len());
        }
        // Identificador: só é procurado na revisão de destino.
        let id_text = text_of(&id_v);
        let mut by_id: Option<Uuid> = None;
        if !id_text.is_empty() {
            match Uuid::parse_str(&id_text) {
                Ok(id)
                    if (level == Some(Level::Service) && items_by_id.contains_key(&id))
                        || (level.is_some_and(|l| l != Level::Service)
                            && nodes_by_id.get(&id).is_some_and(|n| {
                                Some(Level::of_node(n.kind)) == level
                            })) =>
                {
                    by_id = Some(id);
                    if let Some(&other) = ids_seen.get(&id) {
                        issues.push(note(
                            Field::Id,
                            format!(
                                "o mesmo identificador aparece também na linha {}.",
                                lines[other].line
                            ),
                        ));
                    }
                    ids_seen.insert(id, lines.len());
                }
                _ => warnings.push(note(
                    Field::Id,
                    "o identificador não é de uma linha deste nível nesta revisão; a linha entra como nova.".into(),
                )),
            }
        }
        let mut changes = Vec::new();
        let mut action = Action::Insert;
        match level {
            Some(Level::Service) => {
                let code = text_of(&code_v);
                let description = text_of(&description_v);
                if code.is_empty()
                    || code.chars().count() > 40
                    || code.chars().any(char::is_control)
                {
                    issues.push(note(
                        Field::Code,
                        "informe o código do serviço, com até 40 caracteres.".into(),
                    ));
                }
                if description.chars().count() < 2
                    || description.chars().count() > 500
                    || description.chars().any(char::is_control)
                {
                    issues.push(note(
                        Field::Description,
                        "a descrição do serviço tem de 2 a 500 caracteres, sem quebra de linha."
                            .into(),
                    ));
                }
                let unit_text = text_of(&unit_v);
                let unit = MeasureUnit::from_str(unit_text.trim()).ok();
                if unit.is_none() {
                    let list: Vec<&str> = MeasureUnit::ALL.iter().map(|u| u.symbol()).collect();
                    issues.push(note(
                        Field::Unit,
                        if unit_text.is_empty() {
                            format!("informe a unidade. Use {}.", list.join(", "))
                        } else {
                            format!(
                                "a unidade {} não está cadastrada. Use {}.",
                                quoted(&unit_text),
                                list.join(", ")
                            )
                        },
                    ));
                }
                let mut number_of = |field: Field, v: &Value, kind: DecimalKind| match decimal_in(
                    v, convention, kind, xlsx,
                ) {
                    Ok(Some(d)) => Some(d),
                    Ok(None) => {
                        if field != Field::Total {
                            issues.push(note(field, "informe o valor.".into()));
                        }
                        None
                    }
                    Err(m) => {
                        issues.push(note(field, m));
                        None
                    }
                };
                let q = number_of(Field::Quantity, &quantity_v, DecimalKind::Quantity)
                    .and_then(|d| Quantity::new(d).ok());
                let p = number_of(Field::UnitPrice, &price_v, DecimalKind::UnitPrice)
                    .and_then(|d| UnitPrice::new(d).ok());
                // Total informativo (P8): nunca rejeita a linha.
                let file_total = informative_total(&total_v, convention);
                if file_total.is_none() && !matches!(total_v, Value::Empty) {
                    warnings.push(note(
                        Field::Total,
                        format!(
                            "o total do arquivo, {}, não foi lido como número; vale o calculado (quantidade vezes preço, truncado em centavos).",
                            quoted(&text_of(&total_v))
                        ),
                    ));
                }
                let computed = match (q, p) {
                    (Some(q), Some(p)) => match rules::line_total(q, p) {
                        Ok(t) => Some(t.value()),
                        Err(_) => {
                            issues.push(note(
                                Field::Quantity,
                                "quantidade vezes preço passa do limite de cálculo.".into(),
                            ));
                            None
                        }
                    },
                    _ => None,
                };
                if let (Some(f), Some(c)) = (file_total, computed)
                    && f != c
                {
                    warnings.push(note(
                        Field::Total,
                        format!(
                            "o total do arquivo é {} e o calculado é {}; vale o calculado (quantidade vezes preço, truncado em centavos).",
                            format_decimal_pt_br(&money(f)),
                            format_decimal_pt_br(&money(c))
                        ),
                    ));
                }
                payload.code = code.clone();
                payload.text = description.clone();
                payload.unit = unit.map(|u| u.symbol().to_owned()).unwrap_or_default();
                payload.quantity = q.map(|q| canonical(q.value())).unwrap_or_default();
                payload.unit_price = p.map(|p| canonical(p.value())).unwrap_or_default();
                payload.total = computed.map(money).unwrap_or_default();
                // Casamento: pelo identificador; sem ele, pelo código no mesmo nível acima.
                let existing = by_id.and_then(|id| items_by_id.get(&id).copied()).or_else(|| {
                    if by_id.is_some() || id_text.is_empty() {
                        let parent = payload.parent_node?;
                        let same: Vec<&TargetItem> = items_by_place
                            .get(&(parent, code.as_str()))
                            .cloned()
                            .unwrap_or_default();
                        if same.len() > 1 {
                            issues.push(note(
                                Field::Code,
                                format!(
                                    "há {} serviços com o código {} neste nível da revisão. Use a coluna ID Canteiro da exportação para dizer qual alterar.",
                                    same.len(),
                                    quoted(&code)
                                ),
                            ));
                            return None;
                        }
                        same.first().copied()
                    } else {
                        None
                    }
                });
                if let Some(e) = existing {
                    payload.target = Some(e.id);
                    if matched_targets.contains(&e.id) && by_id.is_none() {
                        issues.push(note(
                            Field::Code,
                            "o mesmo serviço da revisão aparece em mais de uma linha.".into(),
                        ));
                    }
                    matched_targets.insert(e.id);
                    if payload.parent_node != Some(e.node) {
                        issues.push(note(
                            Field::Item,
                            "o serviço existente está em outro nível da planilha. Mudança de posição não é feita pela importação; use Recortar e Colar na planilha.".into(),
                        ));
                    }
                    if e.code != code || unit.is_some_and(|u| u.symbol() != e.unit) {
                        issues.push(note(
                            Field::Unit,
                            format!(
                                "código e unidade de um serviço existente não mudam (hoje {} em {}). Para trocar, exclua o serviço na planilha e importe-o como novo.",
                                quoted(&e.code),
                                e.unit
                            ),
                        ));
                    }
                    if e.description != description {
                        changes.push(Change {
                            field: "Descrição".into(),
                            before: e.description.clone(),
                            after: description.clone(),
                        });
                    }
                    if let Some(q) = q
                        && q.value() != e.quantity
                    {
                        changes.push(Change {
                            field: "Quantidade".into(),
                            before: format_decimal_pt_br(&canonical(e.quantity)),
                            after: format_decimal_pt_br(&canonical(q.value())),
                        });
                    }
                    if let Some(p) = p
                        && p.value() != e.unit_price
                    {
                        changes.push(Change {
                            field: "Preço unitário".into(),
                            before: format_decimal_pt_br(&canonical(e.unit_price)),
                            after: format_decimal_pt_br(&canonical(p.value())),
                        });
                    }
                    action = if changes.is_empty() {
                        Action::Unchanged
                    } else {
                        Action::Update
                    };
                    if let Some(c) = computed {
                        payload.delta =
                            canonical(c.checked_sub(e.total).map_err(|_| FileProblem::TooMany)?);
                    }
                } else if let Some(c) = computed {
                    payload.delta = canonical(c);
                }
            }
            Some(lv) => {
                let title = text_of(&description_v);
                if title.is_empty()
                    || title.chars().count() > 200
                    || title.chars().any(char::is_control)
                {
                    issues.push(note(
                        Field::Description,
                        "o nome do nível tem de 1 a 200 caracteres, sem quebra de linha.".into(),
                    ));
                }
                for (field, v) in [
                    (Field::Unit, &unit_v),
                    (Field::Quantity, &quantity_v),
                    (Field::UnitPrice, &price_v),
                ] {
                    if !matches!(v, Value::Empty) {
                        issues.push(note(
                            field,
                            format!("{} não tem unidade, quantidade nem preço; esses valores ficam nos serviços.", lv.label()),
                        ));
                    }
                }
                payload.text = title.clone();
                if lv == Level::Group {
                    let code = text_of(&group_v);
                    match target.groups.get(&code) {
                        Some((id, true)) => payload.group = Some(*id),
                        Some((_, false)) => issues.push(note(
                            Field::ServiceGroup,
                            format!(
                                "o grupo de serviço {} está inativo. Escolha um grupo ativo.",
                                quoted(&code)
                            ),
                        )),
                        None => issues.push(note(
                            Field::ServiceGroup,
                            if code.is_empty() {
                                "informe o código do grupo de serviço cadastrado na empresa.".into()
                            } else {
                                format!(
                                    "o grupo de serviço {} não está cadastrado na empresa.",
                                    quoted(&code)
                                )
                            },
                        )),
                    }
                }
                let kind = lv.node_kind();
                let existing = by_id
                    .and_then(|id| nodes_by_id.get(&id).copied())
                    .or_else(|| {
                        (id_text.is_empty() || by_id.is_some())
                            .then(|| {
                                let kind = kind?;
                                nodes_by_place
                                    .get(&(kind.as_str(), payload.parent_node, title.as_str()))?
                                    .iter()
                                    .find(|n| {
                                        lv != Level::Group
                                            || n.group_code.as_deref()
                                                == Some(text_of(&group_v).as_str())
                                    })
                                    .copied()
                            })
                            .flatten()
                    });
                if let Some(e) = existing {
                    payload.target = Some(e.id);
                    if matched_targets.contains(&e.id) && by_id.is_none() {
                        issues.push(note(
                            Field::Description,
                            "o mesmo nível da revisão aparece em mais de uma linha.".into(),
                        ));
                    }
                    matched_targets.insert(e.id);
                    if e.parent != payload.parent_node {
                        issues.push(note(
                            Field::Item,
                            "o nível existente está em outro lugar da planilha. Mudança de posição não é feita pela importação; use Mover nível.".into(),
                        ));
                    }
                    if lv == Level::Group
                        && e.group_code.as_deref() != Some(text_of(&group_v).as_str())
                    {
                        issues.push(note(
                            Field::ServiceGroup,
                            "o grupo de serviço de um grupo existente não muda.".into(),
                        ));
                    }
                    if e.title != title {
                        changes.push(Change {
                            field: "Nome".into(),
                            before: e.title.clone(),
                            after: title.clone(),
                        });
                    }
                    action = if changes.is_empty() {
                        Action::Unchanged
                    } else {
                        Action::Update
                    };
                }
            }
            None => {}
        }
        if !issues.is_empty() {
            action = Action::Rejected;
        }
        lines.push(Line {
            line: r,
            item: if number.is_empty() { item_text } else { number },
            action,
            issues,
            warnings,
            changes,
            payload,
        });
    }
    if lines.is_empty() {
        return Err(FileProblem::NoRows);
    }
    // Número repetido: todas as linhas com ele são rejeitadas.
    for line in &mut lines {
        if duplicated.contains(&line.item) {
            line.action = Action::Rejected;
            line.issues.push(Note {
                cell: mapping
                    .get(&Field::Item)
                    .map(|c| format!("{}{}", column_name(*c), line.line))
                    .unwrap_or_default(),
                column: Field::Item.header().into(),
                message: format!(
                    "o número {} aparece em mais de uma linha.",
                    quoted(&line.item)
                ),
            });
        }
    }
    // Linha abaixo de uma linha rejeitada também é rejeitada, citando a de cima.
    let index: BTreeMap<u32, usize> = lines.iter().enumerate().map(|(i, l)| (l.line, i)).collect();
    for i in 0..lines.len() {
        if let Some(parent) = lines[i].payload.parent_line
            && let Some(&p) = index.get(&parent)
            && lines[p].action == Action::Rejected
            && lines[i].action != Action::Rejected
        {
            lines[i].action = Action::Rejected;
            let cell = mapping
                .get(&Field::Item)
                .map(|c| format!("{}{}", column_name(*c), lines[i].line))
                .unwrap_or_default();
            lines[i].issues.push(Note {
                cell,
                column: Field::Item.header().into(),
                message: format!("o nível acima, na linha {parent}, foi rejeitado."),
            });
        }
    }
    let new_items = lines
        .iter()
        .filter(|l| l.payload.level == Some(Level::Service) && l.action == Action::Insert)
        .count();
    let new_nodes = lines
        .iter()
        .filter(|l| l.payload.level != Some(Level::Service) && l.action == Action::Insert)
        .count();
    if target.items.len() + new_items > rules::MAX_ITEMS
        || target.nodes.len() + new_nodes > rules::MAX_NODES
    {
        return Err(FileProblem::TooMany);
    }
    let absent = target.items.len() + target.nodes.len() - matched_targets.len();
    Ok(Analysis { lines, absent })
}

/// Linhas a excluir junto com as escolhidas: as de baixo delas no arquivo.
pub(crate) fn with_descendants(
    lines: &[(u32, Option<u32>)],
    chosen: &BTreeSet<u32>,
) -> BTreeSet<u32> {
    let mut out = chosen.clone();
    loop {
        let before = out.len();
        for (line, parent) in lines {
            if parent.is_some_and(|p| out.contains(&p)) {
                out.insert(*line);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Metadados da exportação, na aba própria ou nas linhas `#` do CSV.
pub(crate) struct Meta {
    pub organization: String,
    pub budget: String,
    pub variation: String,
    pub revision: i32,
    pub version: i64,
    pub state: String,
    pub issued_at: String,
}

/// Entrada da tabela de exportação.
pub(crate) enum ExportValue {
    Text(String),
    Number(String),
    Money(String),
    Empty,
}

fn segments_key(number: &str) -> Vec<u32> {
    number.split('.').filter_map(|s| s.parse().ok()).collect()
}

/// Tabela da exportação: cabeçalho e linhas em ordem de item, com níveis e serviços.
pub(crate) fn export_table(target: &Target) -> Vec<Vec<ExportValue>> {
    let mut entries: Vec<(Vec<u32>, Vec<ExportValue>)> = Vec::new();
    for n in &target.nodes {
        entries.push((
            segments_key(&n.number),
            vec![
                ExportValue::Text(n.number.clone()),
                ExportValue::Text(Level::of_node(n.kind).label().into()),
                ExportValue::Empty,
                ExportValue::Text(n.title.clone()),
                ExportValue::Empty,
                ExportValue::Empty,
                ExportValue::Empty,
                ExportValue::Empty,
                n.group_code
                    .clone()
                    .map(ExportValue::Text)
                    .unwrap_or(ExportValue::Empty),
                ExportValue::Empty,
                ExportValue::Text(n.id.to_string()),
            ],
        ));
    }
    for i in &target.items {
        entries.push((
            segments_key(&i.number),
            vec![
                ExportValue::Text(i.number.clone()),
                ExportValue::Text(Level::Service.label().into()),
                ExportValue::Text(i.code.clone()),
                ExportValue::Text(i.description.clone()),
                ExportValue::Text(i.unit.clone()),
                ExportValue::Number(canonical(i.quantity)),
                ExportValue::Number(canonical(i.unit_price)),
                ExportValue::Money(money(i.total)),
                ExportValue::Empty,
                ExportValue::Text(i.origin.clone()),
                ExportValue::Text(i.id.to_string()),
            ],
        ));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = vec![
        Field::ALL
            .iter()
            .map(|f| ExportValue::Text(f.header().into()))
            .collect::<Vec<_>>(),
    ];
    out.extend(entries.into_iter().map(|e| e.1));
    out
}

/// Pares chave e valor dos metadados.
pub(crate) fn meta_pairs(
    meta: &Meta,
    services: usize,
    total: ExactDecimal,
    data_sha256: &str,
) -> Vec<(String, String)> {
    vec![
        ("Formato".into(), FORMAT.into()),
        (
            "Política de cálculo".into(),
            format!(
                "{} / {}",
                rules::BUDGET_POLICY,
                canteiro_domain::decimal::POLICY_ID
            ),
        ),
        ("Empresa".into(), meta.organization.clone()),
        ("Orçamento".into(), meta.budget.clone()),
        ("Variação".into(), meta.variation.clone()),
        ("Revisão".into(), meta.revision.to_string()),
        ("Versão da revisão".into(), meta.version.to_string()),
        ("Situação".into(), meta.state.clone()),
        (
            "Filtro".into(),
            "Todos os níveis e serviços ativos da revisão".into(),
        ),
        ("Serviços".into(), services.to_string()),
        ("Total (R$)".into(), money(total)),
        ("Emitido em".into(), meta.issued_at.clone()),
        ("SHA-256 dos dados".into(), data_sha256.into()),
    ]
}

/// Texto canônico dos dados, para o hash registrado nos metadados.
pub(crate) fn data_text(table: &[Vec<ExportValue>]) -> String {
    let mut out = String::new();
    for row in table {
        let cells: Vec<String> = row
            .iter()
            .map(|c| match c {
                ExportValue::Text(t) | ExportValue::Number(t) | ExportValue::Money(t) => {
                    format!("{}:{t}", t.len())
                }
                ExportValue::Empty => "0:".into(),
            })
            .collect();
        out.push_str(&cells.join("|"));
        out.push('\n');
    }
    out
}

/// Número no formato brasileiro sem separador de milhar (`1234,56`, `1000`): nunca
/// ambíguo na leitura, que recusa o ponto sozinho.
pub(crate) fn plain_pt_br(canonical: &str) -> String {
    canonical.replace('.', ",")
}

/// Célula da exportação em XLSX: números como número, com o texto no formato
/// brasileiro quando a planilha não os guardaria com exatidão.
pub(crate) fn xlsx_value(value: &ExportValue) -> canteiro_spreadsheet::Out {
    use canteiro_spreadsheet::{NumberStyle, Out};
    match value {
        ExportValue::Text(t) => Out::Text(t.clone()),
        ExportValue::Number(n) => Out::Number {
            canonical: n.clone(),
            fallback: plain_pt_br(n),
            style: NumberStyle::Precise,
        },
        ExportValue::Money(n) => Out::Number {
            canonical: n.clone(),
            fallback: plain_pt_br(n),
            style: NumberStyle::Money,
        },
        ExportValue::Empty => Out::Empty,
    }
}

/// Valor para CSV na convenção escolhida.
pub(crate) fn csv_value(value: &ExportValue, convention: NumericConvention) -> String {
    match value {
        ExportValue::Text(t) => t.clone(),
        ExportValue::Number(n) | ExportValue::Money(n) => match convention {
            NumericConvention::PtBr => plain_pt_br(n),
            NumericConvention::Canonical => n.clone(),
        },
        ExportValue::Empty => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Cell {
        if s.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(s.into())
        }
    }
    fn row(n: u32, cells: &[&str]) -> Row {
        Row {
            number: n,
            cells: cells.iter().map(|c| t(c)).collect(),
        }
    }
    fn header() -> Row {
        Row {
            number: 1,
            cells: Field::ALL
                .iter()
                .map(|f| Cell::Text(f.header().into()))
                .collect(),
        }
    }
    fn target() -> Target {
        let mut groups = BTreeMap::new();
        groups.insert("SG-1".to_string(), (Uuid::from_u128(1), true));
        groups.insert("SG-0".to_string(), (Uuid::from_u128(2), false));
        Target {
            groups,
            ..Target::default()
        }
    }
    fn run(rows: Vec<Row>, convention: NumericConvention, target: &Target) -> Analysis {
        let (h, mapping, _) = find_header(&rows).unwrap();
        analyze(&rows, h, &mapping, convention, target).unwrap()
    }

    #[test]
    fn brazilian_text_keeps_the_exact_value_and_point_convention_refuses_it() {
        let rows = vec![
            header(),
            row(2, &["1", "Grupo", "", "Fundações", "", "", "", "", "SG-1"]),
            row(3, &["1.1", "Etapa", "", "Estacas"]),
            row(
                4,
                &[
                    "1.1.1",
                    "Serviço",
                    "EST-1",
                    "Estaca fictícia",
                    "m",
                    "1.234,56",
                    "0,335",
                    "413,57",
                ],
            ),
        ];
        let a = run(rows.clone(), NumericConvention::PtBr, &target());
        let s = &a.lines[2];
        assert_eq!(s.action, Action::Insert, "{:?}", s.issues);
        assert_eq!(s.payload.quantity, "1234.56");
        assert_eq!(s.payload.unit_price, "0.335");
        // 1234,56 × 0,335 = 413,5776 → 413,57 truncado.
        assert_eq!(s.payload.total, "413.57");
        assert!(s.warnings.is_empty());
        let b = run(rows, NumericConvention::Canonical, &target());
        assert_eq!(b.lines[2].action, Action::Rejected);
        assert!(
            b.lines[2]
                .issues
                .iter()
                .any(|i| i.cell == "F4" && i.message.contains("ponto decimal"))
        );
    }

    #[test]
    fn sheet_numbers_are_exact_and_precision_or_scale_beyond_the_limit_is_refused() {
        assert_eq!(from_sheet_number("1234.56").unwrap(), "1234.56");
        assert_eq!(from_sheet_number("1.5E-7").unwrap(), "0.00000015");
        assert_eq!(from_sheet_number("1.2E3").unwrap(), "1200");
        assert_eq!(
            from_sheet_number("0.30000000000000004").unwrap(),
            "0.30000000000000004"
        );
        let n = |raw: &str| {
            decimal(
                &Value::Number(raw.into()),
                NumericConvention::PtBr,
                DecimalKind::Quantity,
            )
        };
        assert_eq!(
            n("1234.56").unwrap().unwrap().to_string(),
            ExactDecimal::from_str("1234.56").unwrap().to_string()
        );
        assert!(n("1.5E-7").unwrap_err().contains("não foi arredondado"));
        assert!(n("0.30000000000000004").unwrap_err().contains("como texto"));
        assert!(n("-5").unwrap_err().contains("negativo"));
        let p = |text: &str, c| decimal(&Value::Text(text.into()), c, DecimalKind::Quantity);
        assert!(
            p("1.234", NumericConvention::PtBr).is_err(),
            "ponto sozinho é ambíguo"
        );
        assert!(p("1,234", NumericConvention::Canonical).is_err());
        assert!(
            p("0,0000001", NumericConvention::PtBr)
                .unwrap_err()
                .contains("não foi arredondado")
        );
        assert!(p("=1+1", NumericConvention::PtBr).is_err());
        assert_eq!(
            p("99999999999999.99", NumericConvention::Canonical)
                .unwrap()
                .unwrap()
                .to_string(),
            "99999999999999.99"
        );
    }

    #[test]
    fn invalid_unit_names_the_cell_and_children_of_rejected_lines_are_rejected() {
        let mut rows = vec![
            header(),
            row(2, &["1", "Grupo", "", "Fundações", "", "", "", "", "SG-1"]),
            row(3, &["1.1", "Etapa", "", "Estacas"]),
        ];
        for k in 1..=999 {
            rows.push(row(
                3 + k,
                &[
                    &format!("1.1.{k}"),
                    "Serviço",
                    &format!("S-{k}"),
                    "Serviço fictício",
                    "m²",
                    "1",
                    "2,00",
                ],
            ));
        }
        rows.push(row(
            1003,
            &[
                "1.1.1000",
                "Serviço",
                "S-1000",
                "Serviço fictício",
                "mt",
                "1",
                "2,00",
            ],
        ));
        rows.push(row(
            1004,
            &["2", "Grupo", "", "Inativo", "", "", "", "", "SG-0"],
        ));
        rows.push(row(1005, &["2.1", "Etapa", "", "Abaixo do inativo"]));
        rows.push(row(
            1006,
            &["2.1.1", "Serviço", "S-X", "Direto", "un", "=1+1", "1"],
        ));
        let a = run(rows, NumericConvention::PtBr, &target());
        let rejected: Vec<&Line> = a
            .lines
            .iter()
            .filter(|l| l.action == Action::Rejected)
            .collect();
        assert_eq!(
            a.lines
                .iter()
                .filter(|l| l.action == Action::Insert)
                .count(),
            1001
        );
        let unit = rejected.iter().find(|l| l.line == 1003).unwrap();
        assert_eq!(unit.issues[0].cell, "E1003");
        assert!(
            unit.issues[0]
                .message
                .contains("\"mt\" não está cadastrada")
        );
        assert!(
            rejected
                .iter()
                .any(|l| l.line == 1004 && l.issues[0].message.contains("inativo"))
        );
        let child = rejected.iter().find(|l| l.line == 1005).unwrap();
        assert!(child.issues[0].message.contains("linha 1004"));
        assert!(rejected.iter().any(|l| l.line == 1006));
        let lines: Vec<(u32, Option<u32>)> = a
            .lines
            .iter()
            .map(|l| (l.line, l.payload.parent_line))
            .collect();
        let excluded = with_descendants(&lines, &BTreeSet::from([1004]));
        assert_eq!(excluded, BTreeSet::from([1004, 1005, 1006]));
    }

    #[test]
    fn formulas_are_never_evaluated_and_structure_rules_hold() {
        let mut rows = vec![
            header(),
            row(2, &["1", "Grupo", "", "G", "", "", "", "", "SG-1"]),
        ];
        rows.push(Row {
            number: 3,
            cells: vec![t("1.1"), t("Etapa"), t(""), t("E")],
        });
        rows.push(Row {
            number: 4,
            cells: vec![
                t("1.1.1"),
                t("Serviço"),
                t("A"),
                t("=HYPERLINK(\"http://x\")"),
                t("m"),
                Cell::Formula {
                    cached: Some(Box::new(Cell::Number("2".into()))),
                    external: false,
                },
                Cell::Formula {
                    cached: Some(Box::new(Cell::Number("3".into()))),
                    external: true,
                },
            ],
        });
        rows.push(Row {
            number: 5,
            cells: vec![
                t("1.1.2"),
                t("Serviço"),
                t("B"),
                t("Sem valor"),
                t("m"),
                Cell::Formula {
                    cached: None,
                    external: false,
                },
                t("1"),
            ],
        });
        rows.push(row(
            6,
            &["1.2", "Serviço", "C", "Direto no grupo", "m", "1", "1"],
        ));
        rows.push(row(
            7,
            &["1.1.1", "Serviço", "D", "Número repetido", "m", "1", "1"],
        ));
        rows.push(row(8, &["3.1", "Etapa", "", "Sem grupo"]));
        let a = run(rows, NumericConvention::PtBr, &target());
        let l4 = a.lines.iter().find(|l| l.line == 4).unwrap();
        assert_eq!(l4.payload.text, "=HYPERLINK(\"http://x\")", "texto literal");
        assert!(
            l4.warnings
                .iter()
                .any(|w| w.cell == "F4" && w.message.contains("não foi executada"))
        );
        assert!(
            l4.issues
                .iter()
                .any(|i| i.cell == "G4" && i.message.contains("outro arquivo"))
        );
        let l5 = a.lines.iter().find(|l| l.line == 5).unwrap();
        assert!(
            l5.issues
                .iter()
                .any(|i| i.message.contains("sem valor guardado"))
        );
        let l6 = a.lines.iter().find(|l| l.line == 6).unwrap();
        assert!(l6.issues.iter().any(|i| i.message.contains("não combina")));
        let l7 = a.lines.iter().find(|l| l.line == 7).unwrap();
        assert!(
            l7.issues
                .iter()
                .any(|i| i.message.contains("mais de uma linha"))
        );
        let l8 = a.lines.iter().find(|l| l.line == 8).unwrap();
        assert!(
            l8.issues
                .iter()
                .any(|i| i.message.contains("não aparece antes"))
        );
    }

    #[test]
    fn headers_are_recognized_by_common_names_and_required_fields_are_reported() {
        let rows = vec![
            row(1, &["#Formato", FORMAT]),
            row(
                2,
                &[
                    "Nº",
                    "Tipo",
                    "Cód.",
                    "Discriminação",
                    "Und",
                    "Qtde",
                    "Valor unitário",
                ],
            ),
        ];
        let (h, m, titles) = find_header(&rows).unwrap();
        assert_eq!(h, 1);
        assert_eq!(m.get(&Field::UnitPrice), Some(&6));
        assert_eq!(titles[3], "Discriminação");
        assert!(missing(&m).is_empty());
        let partial = vec![row(1, &["Código", "Unidade", "Quantidade"])];
        let (_, m, _) = find_header(&partial).unwrap();
        assert_eq!(missing(&m), REQUIRED.to_vec());
    }

    // Revisão 019 (B1): expoentes extremos e mantissas longas, de célula numérica lida ou
    // guardada antes da correção do leitor, não entram em pânico nem alocam além do texto.
    #[test]
    fn hostile_exponents_and_long_mantissas_are_refused_without_panic() {
        let long = "9".repeat(10_000);
        let huge = format!("1E{}", "9".repeat(30));
        for raw in [
            "1E-2147483648",
            "1E2147483647",
            "-1E-2147483648",
            "9E-41",
            "1E41",
            huge.as_str(),
            long.as_str(),
        ] {
            assert!(from_sheet_number(raw).is_err(), "{raw:.40}");
            assert!(
                decimal(
                    &Value::Number(raw.into()),
                    NumericConvention::PtBr,
                    DecimalKind::Quantity
                )
                .is_err(),
                "{raw:.40}"
            );
        }
        // A linha com a célula hostil é rejeitada com a célula e o motivo.
        let mut rows = vec![
            header(),
            row(2, &["1", "Grupo", "", "Fundações", "", "", "", "", "SG-1"]),
            row(3, &["1.1", "Etapa", "", "Estacas"]),
            row(
                4,
                &["1.1.1", "Serviço", "EST-1", "Estaca fictícia", "m", "", "2"],
            ),
        ];
        rows[3].cells[5] = Cell::Number("1E-2147483648".into());
        let a = run(rows, NumericConvention::PtBr, &target());
        assert_eq!(a.lines[2].action, Action::Rejected);
        assert!(
            a.lines[2].issues.iter().any(|i| i.cell == "F4"),
            "{:?}",
            a.lines[2].issues
        );
    }

    // Revisão 019 (I2): a coluna Total é informativa; total de fórmula não truncado, com
    // mais casas ou 17 dígitos, vira aviso e não rejeita a linha.
    #[test]
    fn informative_total_with_many_digits_only_warns() {
        for (total, text) in [
            (Cell::Number("2901.2075999999997".into()), false),
            (Cell::Number("2901.2076".into()), false),
            (
                Cell::Formula {
                    cached: Some(Box::new(Cell::Number("2901.2075999999997".into()))),
                    external: false,
                },
                false,
            ),
            (Cell::Text("2.901,2076".into()), true),
            (Cell::Text("não informado".into()), true),
        ] {
            let mut rows = vec![
                header(),
                row(2, &["1", "Grupo", "", "Fundações", "", "", "", "", "SG-1"]),
                row(3, &["1.1", "Etapa", "", "Estacas"]),
                row(
                    4,
                    &[
                        "1.1.1",
                        "Serviço",
                        "EST-1",
                        "Estaca fictícia",
                        "m",
                        "1234,56",
                        "2,35",
                    ],
                ),
            ];
            rows[3].cells.push(total.clone());
            let a = run(rows, NumericConvention::PtBr, &target());
            let s = &a.lines[2];
            assert_eq!(s.action, Action::Insert, "{total:?} {:?}", s.issues);
            assert_eq!(s.payload.total, "2901.21");
            assert!(
                s.warnings.iter().any(|w| w.cell == "H4"),
                "{total:?} {text} {:?}",
                s.warnings
            );
        }
    }

    // Revisão 019 (M3): depois do cabeçalho, linha cuja coluna A começa com # é dado, não
    // metadado, e não some em silêncio.
    #[test]
    fn hash_codes_after_the_header_are_data_rows() {
        let rows = vec![
            row(1, &["#Formato", FORMAT]),
            row(
                2,
                &[
                    "Código",
                    "Item",
                    "Nível",
                    "Descrição",
                    "Unidade",
                    "Quantidade",
                    "Preço unitário (R$)",
                    "Grupo de serviço",
                ],
            ),
            row(3, &["", "1", "Grupo", "Fundações", "", "", "", "SG-1"]),
            row(4, &["", "1.1", "Etapa", "Estacas"]),
            row(
                5,
                &["#12", "1.1.1", "Serviço", "Estaca fictícia", "m", "1", "2"],
            ),
            row(
                6,
                &["#ref", "1.1.2", "Serviço", "Outra estaca", "m", "1", "2"],
            ),
        ];
        let a = run(rows, NumericConvention::PtBr, &target());
        let codes: Vec<&str> = a
            .lines
            .iter()
            .filter(|l| l.payload.level == Some(Level::Service))
            .map(|l| l.payload.code.as_str())
            .collect();
        assert_eq!(codes, vec!["#12", "#ref"]);
        assert!(
            a.lines
                .iter()
                .all(|l| l.action == Action::Insert || l.payload.level != Some(Level::Service))
        );
    }
}
