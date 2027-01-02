//! #60, MED04 e BR27. Implantação assistida de obra e contrato com histórico.
//! O arquivo versionado é lido linha a linha; cada recusa aponta linha e campo.
//! Valores informados no sistema anterior são preservados e a diferença para a
//! política de cálculo atual fica explícita, exigindo aprovação antes do aceite.
use crate::{
    CivilDate,
    decimal::{ExactDecimal, Factor, Money, Percent, Quantity},
    measurement_calculation::{MeasurementBasis, MeasurementError, OpeningBalance},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const FORMAT: &str = "canteiro-implantacao/1";
pub const MAX_BYTES: usize = 1_048_576;
pub const MAX_ROWS: usize = 5_000;
pub const COLUMNS: [&str; 11] = [
    "tipo",
    "referencia",
    "inicio",
    "fim",
    "quantidade",
    "percentual",
    "valor",
    "reajuste",
    "situacao",
    "descricao",
    "sha256",
];
const MAX_TEXT: usize = 200;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum FileError {
    #[error(
        "O arquivo passa de 1 MiB. Divida a implantação por obra ou retire anexos colados no texto."
    )]
    TooLarge,
    #[error("O arquivo precisa estar em UTF-8. Salve a planilha como CSV UTF-8 e envie de novo.")]
    Encoding,
    #[error(
        "A primeira linha deve ser formato;canteiro-implantacao/1. Use o modelo desta tela para não misturar versões."
    )]
    Format,
    #[error(
        "A segunda linha deve conter as colunas tipo;referencia;inicio;fim;quantidade;percentual;valor;reajuste;situacao;descricao;sha256, nessa ordem."
    )]
    Header,
    #[error("O arquivo não tem linhas de dados depois do cabeçalho.")]
    Empty,
    #[error("O arquivo passa de 5.000 linhas. Divida a implantação por obra.")]
    TooManyRows,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowKind {
    Origin,
    Balance,
    Measurement,
    Index,
    Title,
    Document,
}

impl RowKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Origin => "origem",
            Self::Balance => "saldo",
            Self::Measurement => "medicao",
            Self::Index => "indice",
            Self::Title => "titulo",
            Self::Document => "documento",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Origin => "Origem",
            Self::Balance => "Saldo por serviço",
            Self::Measurement => "Medição histórica",
            Self::Index => "Índice histórico",
            Self::Title => "Título histórico",
            Self::Document => "Documento histórico",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        [
            Self::Origin,
            Self::Balance,
            Self::Measurement,
            Self::Index,
            Self::Title,
            Self::Document,
        ]
        .into_iter()
        .find(|k| k.key() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleSituation {
    Settled,
    Open,
}

impl TitleSituation {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Settled => "liquidado",
            Self::Open => "em_aberto",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Settled => "Liquidado no sistema anterior",
            Self::Open => "Em aberto, informado pelo sistema anterior",
        }
    }
}

/// Conteúdo interpretado de uma linha válida do arquivo.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum RowData {
    Origin {
        system: String,
        responsible: String,
        cutoff: CivilDate,
    },
    Balance {
        line: String,
        quantity: Option<Quantity>,
        percent: Option<Percent>,
        informed: Money,
        adjustment: Option<Money>,
        note: String,
    },
    Measurement {
        number: String,
        starts_on: CivilDate,
        ends_on: CivilDate,
        informed: Money,
        adjustment: Option<Money>,
    },
    Index {
        name: String,
        competence: String,
        value: Factor,
    },
    Title {
        number: String,
        due_on: CivilDate,
        amount: Money,
        situation: TitleSituation,
        note: String,
    },
    Document {
        name: String,
        sha256: String,
        note: String,
    },
}

impl RowData {
    pub fn kind(&self) -> RowKind {
        match self {
            Self::Origin { .. } => RowKind::Origin,
            Self::Balance { .. } => RowKind::Balance,
            Self::Measurement { .. } => RowKind::Measurement,
            Self::Index { .. } => RowKind::Index,
            Self::Title { .. } => RowKind::Title,
            Self::Document { .. } => RowKind::Document,
        }
    }
    /// Referência exibida e exportada para reconstruir a relação.
    pub fn reference(&self) -> String {
        match self {
            Self::Origin { system, .. } => system.clone(),
            Self::Balance { line, .. } => line.clone(),
            Self::Measurement { number, .. } | Self::Title { number, .. } => number.clone(),
            Self::Index {
                name, competence, ..
            } => format!("{name} {competence}"),
            Self::Document { sha256, .. } => sha256.clone(),
        }
    }
}

/// Motivo localizado de recusa: linha do arquivo, coluna e orientação.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineError {
    pub field: String,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParsedLine {
    /// Número da linha no arquivo, contando as duas linhas de cabeçalho.
    pub line: u32,
    pub kind: Option<RowKind>,
    pub reference: String,
    pub data: Option<RowData>,
    pub error: Option<LineError>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedFile {
    pub lines: Vec<ParsedLine>,
}

impl ParsedFile {
    pub fn origin(&self) -> Option<(&str, &str, CivilDate)> {
        self.lines.iter().find_map(|l| match &l.data {
            Some(RowData::Origin {
                system,
                responsible,
                cutoff,
            }) if l.error.is_none() => Some((system.as_str(), responsible.as_str(), *cutoff)),
            _ => None,
        })
    }
}

fn split(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    let mut at_start = true;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' && at_start {
            quoted = true;
            at_start = false;
        } else if c == ';' {
            out.push(std::mem::take(&mut cell));
            at_start = true;
        } else {
            cell.push(c);
            at_start = false;
        }
    }
    if quoted {
        return None;
    }
    out.push(cell);
    Some(out)
}

fn err(field: &str, message: impl Into<String>) -> LineError {
    LineError {
        field: field.to_owned(),
        message: message.into(),
    }
}

/// Decimal com vírgula e sem separador de milhar. Ponto nunca é aceito, para
/// não confundir milhar com casas decimais.
pub fn parse_decimal(value: &str, field: &str, scale: u32) -> Result<ExactDecimal, LineError> {
    let text = value.trim();
    if text.contains('.') {
        return Err(err(
            field,
            "Use vírgula para separar as casas decimais, sem ponto de milhar. Exemplo: 1234,56.",
        ));
    }
    let canonical = text.replace(',', ".");
    let parsed: ExactDecimal = canonical
        .parse()
        .map_err(|_| err(field, "Informe um número. Exemplo: 1234,56."))?;
    if parsed.scale() > scale {
        return Err(err(
            field,
            format!("Use no máximo {scale} casas depois da vírgula."),
        ));
    }
    Ok(parsed)
}

fn money(value: &str, field: &str) -> Result<Money, LineError> {
    Money::new(parse_decimal(value, field, 2)?)
        .map_err(|_| err(field, "O valor é grande demais para um valor financeiro."))
}

fn date(value: &str, field: &str) -> Result<CivilDate, LineError> {
    value.trim().parse().map_err(|_| {
        err(
            field,
            "Informe a data no formato AAAA-MM-DD. Exemplo: 2026-03-31.",
        )
    })
}

fn text(value: &str, field: &str, min: usize, label: &str) -> Result<String, LineError> {
    let value = value.trim();
    let size = value.chars().count();
    if size < min || size > MAX_TEXT || value.chars().any(char::is_control) {
        return Err(err(
            field,
            if min > 0 {
                format!("Informe {label}, com até {MAX_TEXT} caracteres.")
            } else {
                format!("Use até {MAX_TEXT} caracteres em {label}.")
            },
        ));
    }
    Ok(value.to_owned())
}

fn competence(value: &str) -> Result<String, LineError> {
    let value = value.trim();
    let valid = value.len() == 7
        && value.as_bytes()[4] == b'-'
        && value[..4].bytes().all(|b| b.is_ascii_digit())
        && value[5..]
            .parse::<u8>()
            .is_ok_and(|m| (1..=12).contains(&m));
    if valid {
        Ok(value.to_owned())
    } else {
        Err(err(
            "referencia",
            "Informe a competência no formato AAAA-MM. Exemplo: 2026-03.",
        ))
    }
}

struct Cells<'a>(&'a [String]);
impl Cells<'_> {
    fn get(&self, name: &str) -> &str {
        let index = COLUMNS.iter().position(|c| *c == name).unwrap_or(0);
        self.0.get(index).map_or("", |v| v.trim())
    }
    /// Coluna que não pertence ao tipo precisa vir vazia.
    fn only(&self, allowed: &[&str], kind: RowKind) -> Result<(), LineError> {
        for name in COLUMNS.iter().skip(1) {
            if !allowed.contains(name) && !self.get(name).is_empty() {
                return Err(err(
                    name,
                    format!("Deixe esta coluna vazia em linhas do tipo {}.", kind.key()),
                ));
            }
        }
        Ok(())
    }
}

fn row(kind: RowKind, c: &Cells<'_>) -> Result<RowData, LineError> {
    match kind {
        RowKind::Origin => {
            c.only(&["referencia", "fim", "descricao"], kind)?;
            Ok(RowData::Origin {
                system: text(c.get("referencia"), "referencia", 2, "o sistema anterior")?,
                responsible: text(
                    c.get("descricao"),
                    "descricao",
                    2,
                    "o responsável pela carga",
                )?,
                cutoff: date(c.get("fim"), "fim")?,
            })
        }
        RowKind::Balance => {
            c.only(
                &[
                    "referencia",
                    "quantidade",
                    "percentual",
                    "valor",
                    "reajuste",
                    "descricao",
                ],
                kind,
            )?;
            let line = text(c.get("referencia"), "referencia", 1, "o código do serviço")?;
            let (q, p) = (c.get("quantidade"), c.get("percentual"));
            if q.is_empty() == p.is_empty() {
                return Err(err(
                    "quantidade",
                    "Informe a quantidade acumulada (preço unitário) ou o percentual acumulado (etapa global), apenas um deles.",
                ));
            }
            let quantity = if q.is_empty() {
                None
            } else {
                Some(
                    Quantity::new(parse_decimal(q, "quantidade", 6)?).map_err(|_| {
                        err(
                            "quantidade",
                            "A quantidade acumulada não pode ser negativa.",
                        )
                    })?,
                )
            };
            let percent = if p.is_empty() {
                None
            } else {
                Some(
                    Percent::new(parse_decimal(p, "percentual", 6)?).map_err(|_| {
                        err(
                            "percentual",
                            "O percentual acumulado deve ficar entre 0 e 100.",
                        )
                    })?,
                )
            };
            let informed = money(c.get("valor"), "valor")?;
            if informed.value().is_negative() {
                return Err(err("valor", "O acumulado informado não pode ser negativo."));
            }
            let adjustment = match c.get("reajuste") {
                "" => None,
                v => Some(money(v, "reajuste")?),
            };
            Ok(RowData::Balance {
                line,
                quantity,
                percent,
                informed,
                adjustment,
                note: text(c.get("descricao"), "descricao", 0, "a descrição")?,
            })
        }
        RowKind::Measurement => {
            c.only(&["referencia", "inicio", "fim", "valor", "reajuste"], kind)?;
            let starts_on = date(c.get("inicio"), "inicio")?;
            let ends_on = date(c.get("fim"), "fim")?;
            if ends_on < starts_on {
                return Err(err("fim", "O fim do período não pode anteceder o início."));
            }
            Ok(RowData::Measurement {
                number: text(c.get("referencia"), "referencia", 1, "o número da medição")?,
                starts_on,
                ends_on,
                informed: money(c.get("valor"), "valor")?,
                adjustment: match c.get("reajuste") {
                    "" => None,
                    v => Some(money(v, "reajuste")?),
                },
            })
        }
        RowKind::Index => {
            c.only(&["referencia", "valor", "descricao"], kind)?;
            let value = Factor::new(parse_decimal(c.get("valor"), "valor", 10)?)
                .map_err(|_| err("valor", "O índice deve ser positivo."))?;
            if value.value().is_zero() {
                return Err(err("valor", "O índice deve ser positivo."));
            }
            Ok(RowData::Index {
                name: text(c.get("descricao"), "descricao", 2, "o nome do índice")?,
                competence: competence(c.get("referencia"))?,
                value,
            })
        }
        RowKind::Title => {
            c.only(
                &["referencia", "fim", "valor", "situacao", "descricao"],
                kind,
            )?;
            let amount = money(c.get("valor"), "valor")?;
            if amount.value().is_negative() || amount.value().is_zero() {
                return Err(err("valor", "O valor do título deve ser positivo."));
            }
            let situation = match c.get("situacao") {
                "liquidado" => TitleSituation::Settled,
                "em_aberto" => TitleSituation::Open,
                _ => return Err(err("situacao", "Informe liquidado ou em_aberto.")),
            };
            Ok(RowData::Title {
                number: text(c.get("referencia"), "referencia", 1, "o número do título")?,
                due_on: date(c.get("fim"), "fim")?,
                amount,
                situation,
                note: text(c.get("descricao"), "descricao", 0, "a descrição")?,
            })
        }
        RowKind::Document => {
            c.only(&["referencia", "descricao", "sha256"], kind)?;
            let sha = c.get("sha256").to_ascii_lowercase();
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(err(
                    "sha256",
                    "Informe o SHA-256 do arquivo com 64 caracteres hexadecimais.",
                ));
            }
            Ok(RowData::Document {
                name: text(c.get("referencia"), "referencia", 2, "o nome do documento")?,
                sha256: sha,
                note: text(c.get("descricao"), "descricao", 0, "a descrição")?,
            })
        }
    }
}

/// Lê o arquivo inteiro. Erros de arquivo recusam a carga; erros de linha
/// ficam registrados com o lote e impedem o aceite.
pub fn parse(bytes: &[u8]) -> Result<ParsedFile, FileError> {
    if bytes.len() > MAX_BYTES {
        return Err(FileError::TooLarge);
    }
    let content = std::str::from_utf8(bytes).map_err(|_| FileError::Encoding)?;
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut rows = content
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l));
    let first = rows.next().and_then(split).unwrap_or_default();
    if first.len() < 2
        || first[0].trim() != "formato"
        || first[1].trim() != FORMAT
        || first.iter().skip(2).any(|c| !c.trim().is_empty())
    {
        return Err(FileError::Format);
    }
    let header = rows.next().and_then(split).unwrap_or_default();
    if header.iter().map(|c| c.trim()).collect::<Vec<_>>() != COLUMNS {
        return Err(FileError::Header);
    }
    let mut lines = Vec::new();
    for (index, raw) in rows.enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        if lines.len() >= MAX_ROWS {
            return Err(FileError::TooManyRows);
        }
        let number = u32::try_from(index + 3).unwrap_or(u32::MAX);
        let mut parsed = ParsedLine {
            line: number,
            kind: None,
            reference: String::new(),
            data: None,
            error: None,
        };
        match split(raw) {
            None => parsed.error = Some(err("tipo", "Há aspas sem fechamento nesta linha.")),
            Some(cells) if cells.len() != COLUMNS.len() => {
                parsed.error = Some(err(
                    "tipo",
                    format!(
                        "A linha tem {} colunas; o formato exige {}. Confira os separadores ponto e vírgula.",
                        cells.len(),
                        COLUMNS.len()
                    ),
                ));
            }
            Some(cells) => {
                let c = Cells(&cells);
                parsed.reference = c.get("referencia").chars().take(MAX_TEXT).collect();
                match RowKind::parse(c.get("tipo")) {
                    None => {
                        parsed.error = Some(err(
                            "tipo",
                            "Use origem, saldo, medicao, indice, titulo ou documento.",
                        ));
                    }
                    Some(kind) => {
                        parsed.kind = Some(kind);
                        match row(kind, &c) {
                            Ok(data) => {
                                parsed.reference = data.reference();
                                parsed.data = Some(data);
                            }
                            Err(e) => parsed.error = Some(e),
                        }
                    }
                }
            }
        }
        lines.push(parsed);
    }
    if lines.is_empty() {
        return Err(FileError::Empty);
    }
    duplicates(&mut lines);
    Ok(ParsedFile { lines })
}

/// Repetições são recusadas na segunda ocorrência, com referência à primeira.
fn duplicates(lines: &mut [ParsedLine]) {
    let mut seen: BTreeMap<(RowKind, String), u32> = BTreeMap::new();
    let mut origins = 0;
    for line in lines.iter_mut() {
        let Some(data) = &line.data else { continue };
        if data.kind() == RowKind::Origin {
            origins += 1;
            if origins > 1 {
                line.error = Some(err(
                    "tipo",
                    "Informe uma única linha de origem por arquivo.",
                ));
            }
            continue;
        }
        let key = (data.kind(), data.reference());
        if let Some(first) = seen.get(&key) {
            line.error = Some(err(
                if data.kind() == RowKind::Document {
                    "sha256"
                } else {
                    "referencia"
                },
                format!("Esta referência já aparece na linha {first}. Deixe uma só linha."),
            ));
        } else {
            seen.insert(key, line.line);
        }
    }
}

/// Resultado da conferência de uma linha contra o contrato e a política atual.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineResult {
    pub line: u32,
    pub calculated: Option<Money>,
    pub difference: Option<Money>,
    pub error: Option<LineError>,
    pub note: Option<String>,
}

impl LineResult {
    pub fn divergent(&self) -> bool {
        self.error.is_none() && self.difference.is_some_and(|d| !d.value().is_zero())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlTotals {
    pub lines: u32,
    pub balances: u32,
    pub balances_informed: Money,
    pub balances_calculated: Money,
    pub balances_difference: Money,
    pub adjustment_informed: Money,
    pub measurements: u32,
    pub measurements_informed: Money,
    pub indices: u32,
    pub titles_settled: Money,
    pub titles_open: Money,
    pub documents: u32,
    pub documents_located: u32,
    pub rejections: u32,
    pub divergences: u32,
}

fn nothing() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero monetário")
}

impl Default for ControlTotals {
    fn default() -> Self {
        Self {
            lines: 0,
            balances: 0,
            balances_informed: nothing(),
            balances_calculated: nothing(),
            balances_difference: nothing(),
            adjustment_informed: nothing(),
            measurements: 0,
            measurements_informed: nothing(),
            indices: 0,
            titles_settled: nothing(),
            titles_open: nothing(),
            documents: 0,
            documents_located: 0,
            rejections: 0,
            divergences: 0,
        }
    }
}

/// Dados do contrato que a conferência precisa, lidos pelo servidor.
pub struct Reference<'a> {
    pub basis: &'a MeasurementBasis,
    pub started_on: CivilDate,
    pub today: CivilDate,
    /// SHA-256 de arquivos já guardados nos documentos desta obra.
    pub stored_documents: &'a BTreeSet<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Simulation {
    pub results: Vec<LineResult>,
    pub totals: ControlTotals,
}

/// Soma no total de controle. Um estouro recusa a linha em vez de esconder o
/// valor: o total mostrado nunca fica menor que o do arquivo.
#[must_use]
fn sum(total: &mut Money, value: Money) -> bool {
    match total
        .value()
        .checked_add(value.value())
        .ok()
        .and_then(|v| Money::new(v).ok())
    {
        Some(next) => {
            *total = next;
            true
        }
        None => false,
    }
}
fn overflow() -> LineError {
    err(
        "valor",
        "A soma dos valores deste lote passa do limite aceito. Divida a carga em lotes menores.",
    )
}
fn difference(left: Money, right: Money) -> Result<Money, MeasurementError> {
    Ok(Money::new(left.value().checked_sub(right.value())?)?)
}

fn measurement_message(e: &MeasurementError) -> String {
    match e {
        MeasurementError::OpeningLine => {
            "Este serviço não existe no contrato desta obra ou a posição passa do contratado. Use o código mostrado na lista de serviços."
                .to_owned()
        }
        other => other.to_string(),
    }
}

/// Confere o lote contra a base contratual vigente. Não grava nada e não
/// reescreve o valor informado: apenas mostra o calculado e a diferença.
pub fn simulate(file: &ParsedFile, reference: &Reference<'_>) -> Simulation {
    let basis = reference.basis;
    let mut totals = ControlTotals::default();
    let mut results = Vec::with_capacity(file.lines.len());
    let cutoff = file.origin().map(|o| o.2);
    let incidence = basis
        .lines
        .iter()
        .any(|l| l.terms.mode() == crate::measurement_calculation::MeasurementMode::Incidence);
    let mut origin_line = None;
    for line in &file.lines {
        totals.lines += 1;
        let mut result = LineResult {
            line: line.line,
            ..LineResult::default()
        };
        if let Some(e) = &line.error {
            result.error = Some(e.clone());
        } else if let Some(data) = &line.data {
            match data {
                RowData::Origin { cutoff, .. } => {
                    origin_line = Some(results.len());
                    if *cutoff < reference.started_on {
                        result.error = Some(err(
                            "fim",
                            format!(
                                "A data de corte não pode anteceder o início da execução, em {}.",
                                reference.started_on
                            ),
                        ));
                    } else if *cutoff > reference.today {
                        result.error =
                            Some(err("fim", "A data de corte não pode estar no futuro."));
                    } else if incidence {
                        result.error =
                            Some(err("tipo", MeasurementError::OpeningIncidence.to_string()));
                    }
                }
                RowData::Balance {
                    line: id,
                    quantity,
                    percent,
                    informed,
                    adjustment,
                    ..
                } => {
                    totals.balances += 1;
                    let position = quantity
                        .map(Quantity::value)
                        .or(percent.map(Percent::value));
                    let mode = basis
                        .lines
                        .iter()
                        .find(|l| &l.id == id)
                        .map(|l| l.terms.mode());
                    use crate::measurement_calculation::MeasurementMode as M;
                    let outcome = match (mode, quantity, percent) {
                        (None, ..) => Err(err(
                            "referencia",
                            "Este serviço não existe no contrato desta obra. Use o código mostrado na lista de serviços.",
                        )),
                        (Some(M::Unit), None, _) => Err(err(
                            "percentual",
                            "Este serviço é medido por quantidade. Informe a quantidade acumulada.",
                        )),
                        (Some(M::Global), _, None) => Err(err(
                            "quantidade",
                            "Esta etapa é medida por percentual. Informe o percentual acumulado.",
                        )),
                        (Some(M::Incidence), ..) => Err(err(
                            "referencia",
                            MeasurementError::OpeningIncidence.to_string(),
                        )),
                        _ => {
                            let position = position.unwrap_or(ExactDecimal::ZERO);
                            match (basis.opening_calculated(id, position), basis.line_limit(id)) {
                                (Ok(calculated), Ok(limit)) => {
                                    if *informed > limit {
                                        Err(err(
                                            "valor",
                                            format!(
                                                "O acumulado informado passa do valor contratado deste serviço, {limit}."
                                            ),
                                        ))
                                    } else {
                                        Ok(calculated)
                                    }
                                }
                                (Err(e), _) | (_, Err(e)) => Err(err(
                                    if quantity.is_some() {
                                        "quantidade"
                                    } else {
                                        "percentual"
                                    },
                                    measurement_message(&e),
                                )),
                            }
                        }
                    };
                    match outcome {
                        Ok(calculated) => {
                            result.calculated = Some(calculated);
                            result.difference = difference(*informed, calculated).ok();
                            // Soma em cópias e só grava se todas couberem: a linha
                            // recusada por estouro não entra em total nenhum.
                            let mut next = (
                                totals.balances_informed,
                                totals.balances_calculated,
                                totals.adjustment_informed,
                            );
                            let fits = sum(&mut next.0, *informed)
                                & sum(&mut next.1, calculated)
                                & adjustment.is_none_or(|a| sum(&mut next.2, a));
                            if fits {
                                (
                                    totals.balances_informed,
                                    totals.balances_calculated,
                                    totals.adjustment_informed,
                                ) = next;
                            } else {
                                result.error = Some(overflow());
                            }
                        }
                        Err(e) => result.error = Some(e),
                    }
                }
                RowData::Measurement {
                    ends_on, informed, ..
                } => {
                    totals.measurements += 1;
                    if cutoff.is_some_and(|c| *ends_on > c) {
                        result.error = Some(err(
                            "fim",
                            "A medição histórica precisa terminar até a data de corte.",
                        ));
                    } else if !sum(&mut totals.measurements_informed, *informed) {
                        result.error = Some(overflow());
                    }
                }
                RowData::Index { competence, .. } => {
                    totals.indices += 1;
                    if cutoff.is_some_and(|c| competence.as_str() > &c.to_string()[..7]) {
                        result.error = Some(err(
                            "referencia",
                            "O índice histórico precisa ser de competência até a data de corte.",
                        ));
                    }
                }
                RowData::Title {
                    amount, situation, ..
                } => match situation {
                    TitleSituation::Settled => {
                        if !sum(&mut totals.titles_settled, *amount) {
                            result.error = Some(overflow());
                        }
                    }
                    TitleSituation::Open => {
                        if sum(&mut totals.titles_open, *amount) {
                            result.note = Some(
                                "Registrado como histórico. Nenhuma cobrança ou baixa é criada."
                                    .into(),
                            );
                        } else {
                            result.error = Some(overflow());
                        }
                    }
                },
                RowData::Document { sha256, .. } => {
                    totals.documents += 1;
                    if reference.stored_documents.contains(sha256) {
                        totals.documents_located += 1;
                        result.note = Some("Arquivo localizado nos documentos da obra.".into());
                    } else {
                        result.note = Some(
                            "Somente a referência foi registrada. Envie o arquivo em Documentos para guardá-lo."
                                .into(),
                        );
                    }
                }
            }
        }
        results.push(result);
    }
    match origin_line {
        None => {
            // Sem origem válida, o lote não tem data de corte nem responsável.
            if let Some(first) = results.first_mut()
                && first.error.is_none()
            {
                first.error = Some(err(
                    "tipo",
                    "Inclua uma linha de origem com o sistema anterior, o responsável e a data de corte.",
                ));
            }
        }
        Some(index) => {
            // Conciliação: medições históricas contra o acumulado por serviço.
            if totals.measurements > 0
                && results[index].error.is_none()
                && let Ok(delta) =
                    difference(totals.measurements_informed, totals.balances_informed)
            {
                results[index].calculated = Some(totals.balances_informed);
                results[index].difference = Some(delta);
                if !delta.value().is_zero() {
                    results[index].note = Some(
                        "A soma das medições históricas difere do acumulado informado por serviço."
                            .into(),
                    );
                }
            }
        }
    }
    totals.balances_difference = difference(totals.balances_informed, totals.balances_calculated)
        .unwrap_or_else(|_| nothing());
    totals.rejections =
        u32::try_from(results.iter().filter(|r| r.error.is_some()).count()).unwrap_or(u32::MAX);
    totals.divergences =
        u32::try_from(results.iter().filter(|r| r.divergent()).count()).unwrap_or(u32::MAX);
    Simulation { results, totals }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchState {
    Loaded,
    Simulated,
    Accepted,
    Reverted,
    Discarded,
}

impl BatchState {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Loaded => "loaded",
            Self::Simulated => "simulated",
            Self::Accepted => "accepted",
            Self::Reverted => "reverted",
            Self::Discarded => "discarded",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Loaded,
            Self::Simulated,
            Self::Accepted,
            Self::Reverted,
            Self::Discarded,
        ]
        .into_iter()
        .find(|s| s.key() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Loaded => "Carregado, aguardando conferência",
            Self::Simulated => "Conferido, aguardando aceite",
            Self::Accepted => "Aceito, saldos em uso",
            Self::Reverted => "Revertido, saldos desativados",
            Self::Discarded => "Descartado",
        }
    }
    /// Lote que mantém a obra em implantação e bloqueia novos atos.
    pub const fn open(self) -> bool {
        matches!(self, Self::Loaded | Self::Simulated)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchAction {
    Simulate,
    ApproveDifference,
    Accept,
    Revert,
    Discard,
}

impl BatchAction {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Simulate => "simulate",
            Self::ApproveDifference => "approve_difference",
            Self::Accept => "accept",
            Self::Revert => "revert",
            Self::Discard => "discard",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Simulate => "Implantação conferida",
            Self::ApproveDifference => "Diferença de implantação aprovada",
            Self::Accept => "Implantação aceita",
            Self::Revert => "Implantação revertida",
            Self::Discard => "Implantação descartada",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum BatchError {
    #[error(
        "Esta etapa não está disponível na situação atual do lote ({0}). Atualize a página para ver a situação."
    )]
    State(&'static str),
    #[error(
        "O lote tem {0} linha(s) recusada(s). Nenhuma linha vale até todas estarem corretas. Descarte este lote e carregue o arquivo corrigido."
    )]
    Rejections(u32),
    #[error(
        "Há {0} diferença(s) entre o valor informado e o cálculo atual sem aprovação. Peça a aprovação antes de aceitar."
    )]
    PendingDifferences(u32),
    #[error("Selecione uma linha com diferença ainda não aprovada.")]
    NotDivergent,
    #[error(
        "Quem carregou o lote não aprova as diferenças. Peça a aprovação a outra pessoa com alçada de aprovação de medição."
    )]
    SameActor,
}

impl BatchState {
    pub fn next(self, action: BatchAction) -> Result<Self, BatchError> {
        match (self, action) {
            (Self::Loaded, BatchAction::Simulate) => Ok(Self::Simulated),
            (Self::Simulated, BatchAction::ApproveDifference) => Ok(Self::Simulated),
            (Self::Simulated, BatchAction::Accept) => Ok(Self::Accepted),
            (Self::Loaded | Self::Simulated, BatchAction::Discard) => Ok(Self::Discarded),
            (Self::Accepted, BatchAction::Revert) => Ok(Self::Reverted),
            (state, _) => Err(BatchError::State(state.label())),
        }
    }
}

/// MED04 e BR27. O lote inteiro vale ou nada vale: qualquer linha recusada
/// impede o aceite, e toda diferença precisa de aprovação registrada.
pub fn acceptance(results: &[LineResult], approved: &BTreeSet<u32>) -> Result<(), BatchError> {
    let rejected = results.iter().filter(|r| r.error.is_some()).count();
    if rejected > 0 {
        return Err(BatchError::Rejections(
            u32::try_from(rejected).unwrap_or(u32::MAX),
        ));
    }
    let pending = results
        .iter()
        .filter(|r| r.divergent() && !approved.contains(&r.line))
        .count();
    if pending > 0 {
        return Err(BatchError::PendingDifferences(
            u32::try_from(pending).unwrap_or(u32::MAX),
        ));
    }
    Ok(())
}

/// Saldos de abertura aceitos, no formato do cálculo de medição.
pub fn balances(file: &ParsedFile) -> Vec<OpeningBalance> {
    file.lines
        .iter()
        .filter(|l| l.error.is_none())
        .filter_map(|l| match &l.data {
            Some(RowData::Balance {
                line,
                quantity,
                percent,
                informed,
                ..
            }) => Some(OpeningBalance {
                line: line.clone(),
                position: quantity
                    .map(Quantity::value)
                    .or(percent.map(Percent::value))
                    .unwrap_or(ExactDecimal::ZERO),
                informed: *informed,
            }),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;

/// MED04. Valor base e reajuste acumulados informados nos saldos aceitos,
/// que passam a ser o acumulado anterior financeiro da primeira medição nova.
pub fn opening_amounts(file: &ParsedFile) -> Result<(Money, Money), crate::decimal::DecimalError> {
    let mut base = ExactDecimal::ZERO;
    let mut adjustment = ExactDecimal::ZERO;
    for line in file.lines.iter().filter(|l| l.error.is_none()) {
        if let Some(RowData::Balance {
            informed,
            adjustment: extra,
            ..
        }) = &line.data
        {
            base = base.checked_add(informed.value())?;
            if let Some(a) = extra {
                adjustment = adjustment.checked_add(a.value())?;
            }
        }
    }
    Ok((Money::new(base)?, Money::new(adjustment)?))
}
