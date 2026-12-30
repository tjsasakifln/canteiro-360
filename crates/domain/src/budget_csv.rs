//! Transporte CSV oficial versionado. Nenhum dado é gravado durante análise de lote.
use crate::{
    ActorId, CivilDate, EntityId,
    budget_lifecycle::{PriceAdjustment, PriceIndex},
    budgets::{
        BudgetLine, BudgetRevision, BudgetSchedule, BudgetState, BudgetVariation, PeriodBasis,
        SchedulePeriod, bounded,
    },
    decimal::{ExactDecimal, Money, Percent, Quantity, UnitPrice},
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    str::FromStr,
};

pub const FORMAT_VERSION: &str = "CANTEIRO-ORCAMENTO-CSV-1";
pub const FORMAT_VERSION_WITH_INDEX: &str = "CANTEIRO-ORCAMENTO-CSV-2";
pub(crate) const HEADER: &[&str] = &[
    "tipo",
    "orcamento",
    "revisao",
    "estado",
    "responsavel",
    "variacao",
    "obra",
    "escopo",
    "grupo",
    "etapa",
    "subetapa",
    "id",
    "codigo",
    "descricao",
    "unidade",
    "quantidade",
    "preco",
    "catalogo",
    "edicao",
];
pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SERVICES: usize = 100_000;
const MAX_VARIATIONS: usize = 500;
const MAX_PERIODS: usize = 10_000;
// Cabeçalho, metadados e cronograma, além dos registros de cada categoria.
pub(crate) const MAX_RECORDS: usize = 3 + MAX_VARIATIONS + MAX_SERVICES + MAX_PERIODS;
pub(crate) const MAX_INDEXED_RECORDS: usize = MAX_RECORDS + MAX_SERVICES;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberLocale {
    Canonical,
    PtBr,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellError {
    pub row: usize,
    pub column: usize,
    pub cause: String,
}
impl std::fmt::Display for CellError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Linha {}, coluna {}: {}",
            self.row, self.column, self.cause
        )
    }
}
impl std::error::Error for CellError {}
fn err(row: usize, col: usize, cause: &str) -> CellError {
    CellError {
        row,
        column: col,
        cause: cause.into(),
    }
}
/// Verifica texto que será exibido ou exportado por planilhas sem executar fórmulas.
pub fn safe(s: &str) -> bool {
    // Planilhas podem ignorar espaços e caracteres invisíveis antes de uma
    // fórmula. A verificação vale para entrada e saída, sem executar conteúdo.
    // Controles de direção e caracteres de largura zero podem esconder um
    // marcador de fórmula do revisor sem alterar sua aparência na planilha.
    // Rejeitamos esses caracteres em qualquer posição, não apenas no início.
    if s.chars().any(|c| {
        (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
            || matches!(
                c,
                '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{180e}' | '\u{feff}'
                    | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{fffe}' | '\u{ffff}' | '\0'
            )
    }) {
        return false;
    }
    // Algumas planilhas também reconhecem os marcadores de largura inteira.
    let visible = s.trim_start_matches(char::is_whitespace);
    !visible
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@' | '＝' | '＋' | '－' | '＠'))
        && !s.chars().any(|c| c == '\0')
}
pub(crate) fn csv_row(cells: &[String], out: &mut String) {
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            out.push(';');
        }
        if cell.chars().any(|c| matches!(c, ';' | '"' | '\n' | '\r')) {
            out.push('"');
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push_str("\r\n");
}
fn export_row(cells: &[String], out: &mut String, row_number: usize) -> Result<(), CellError> {
    // Contar o transporte real antes de aumentar o buffer, inclusive aspas
    // duplicadas, separadores, CRLF e bytes UTF-8.
    let mut row_bytes = cells.len().saturating_sub(1) + 2;
    for (col, value) in cells.iter().enumerate() {
        if value.len() > 10_000 {
            return Err(err(row_number, col + 1, "Célula excede o limite."));
        }
        if !safe(value) {
            return Err(err(
                row_number,
                col + 1,
                "Campo pode ser interpretado como fórmula ao abrir a planilha.",
            ));
        }
        if value
            .bytes()
            .enumerate()
            .any(|(i, b)| b == b'\r' && value.as_bytes().get(i + 1) != Some(&b'\n'))
        {
            return Err(err(
                row_number,
                col + 1,
                "Quebra de linha CR isolada não permitida; use LF ou CRLF.",
            ));
        }
        // Campos do orçamento são de linha única no domínio. O transporte
        // CSV admite CRLF entre registros, mas não dentro desses campos.
        if value.chars().any(char::is_control) {
            return Err(err(
                row_number,
                col + 1,
                "Campo do orçamento não admite caracteres de controle.",
            ));
        }
        row_bytes += value.len();
        if value
            .bytes()
            .any(|b| matches!(b, b';' | b'"' | b'\n' | b'\r'))
        {
            row_bytes += 2 + value.bytes().filter(|&b| b == b'"').count();
        }
    }
    if out.len().saturating_add(row_bytes) > MAX_BYTES {
        return Err(err(row_number, 1, "Exportação acima do limite de 8 MiB."));
    }
    csv_row(cells, out);
    Ok(())
}
fn canonical_to_locale(value: String, locale: NumberLocale) -> String {
    if locale == NumberLocale::PtBr {
        value.replace('.', ",")
    } else {
        value
    }
}
pub(crate) fn locale_number(
    value: &str,
    locale: NumberLocale,
    row: usize,
    col: usize,
) -> Result<String, CellError> {
    if value.is_empty() || !safe(value) {
        return Err(err(row, col, "Número inválido."));
    }
    if locale == NumberLocale::Canonical {
        if value.contains(',') {
            return Err(err(row, col, "Use ponto como separador decimal."));
        }
        return Ok(value.to_owned());
    }
    let (integer, fraction) = value.split_once(',').unwrap_or((value, ""));
    if !integer.chars().all(|c| c.is_ascii_digit() || c == '.')
        || !fraction.bytes().all(|c| c.is_ascii_digit())
        || value.matches(',').count() > 1
        || integer.is_empty()
        || (value.contains(',') && fraction.is_empty())
    {
        return Err(err(row, col, "Confira milhar e separador decimal pt-BR."));
    }
    let chunks: Vec<_> = integer.split('.').collect();
    if chunks.len() > 1
        && (chunks[0].is_empty()
            || chunks[0].len() > 3
            || !chunks.iter().skip(1).all(|g| g.len() == 3))
    {
        return Err(err(row, col, "Agrupamento de milhares inválido."));
    }
    let normalized = integer.replace('.', "");
    let value = if fraction.is_empty() {
        normalized
    } else {
        format!("{normalized}.{fraction}")
    };
    Ok(value)
}
pub(crate) fn parse_csv(
    input: &str,
    columns: usize,
    max_rows: usize,
) -> Result<(Vec<Vec<String>>, Vec<usize>), CellError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.len() > MAX_BYTES {
        return Err(err(1, 1, "Arquivo acima do limite de 8 MiB."));
    }
    let mut rows = Vec::new();
    // Índice da linha física inicial, inclusive para campos com quebras de linha.
    let mut starts = Vec::new();
    let mut physical_line = 1_usize;
    let mut record_start = 1_usize;
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                    closed = true;
                }
            } else {
                if ch == '\r' && chars.peek() != Some(&'\n') {
                    return Err(err(
                        physical_line,
                        row.len() + 1,
                        "Quebra de linha CR isolada não permitida; use LF ou CRLF.",
                    ));
                }
                if ch == '\n' {
                    physical_line += 1;
                }
                cell.push(ch);
            }
            if cell.len() > 10_000 {
                return Err(err(record_start, row.len() + 1, "Célula excede o limite."));
            }
            continue;
        }
        match ch {
            '"' if cell.is_empty() && !closed => quoted = true,
            ';' => {
                // Não alocar milhões de células vazias em um registro malformado.
                if row.len() + 1 >= columns {
                    return Err(err(
                        record_start,
                        columns + 1,
                        "Quantidade de colunas incompatível com o formato oficial.",
                    ));
                }
                row.push(std::mem::take(&mut cell));
                closed = false;
            }
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                starts.push(record_start);
                physical_line += 1;
                record_start = physical_line;
                closed = false;
            }
            '\r' if chars.peek() == Some(&'\n') => {
                chars.next();
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                starts.push(record_start);
                physical_line += 1;
                record_start = physical_line;
                closed = false;
            }
            '\r' => {
                return Err(err(
                    physical_line,
                    row.len() + 1,
                    "Quebra de linha CR isolada não permitida; use LF ou CRLF.",
                ));
            }
            _ if closed => {
                return Err(err(
                    physical_line,
                    row.len() + 1,
                    "Texto após campo entre aspas.",
                ));
            }
            '"' => return Err(err(physical_line, row.len() + 1, "Aspas sem abertura.")),
            _ => cell.push(ch),
        }
        if cell.len() > 10_000 {
            return Err(err(record_start, row.len() + 1, "Célula excede o limite."));
        }
        if rows.len() > max_rows {
            return Err(err(starts[max_rows], 1, "Limite de linhas excedido."));
        }
    }
    if quoted {
        return Err(err(
            physical_line,
            row.len() + 1,
            "Campo entre aspas não foi fechado.",
        ));
    }
    // Um campo vazio entre aspas é um registro, mesmo no fim sem LF.
    if closed || !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
        starts.push(record_start);
    }
    // A última linha também conta, mesmo sem quebra de linha no fim.
    // O limite não pode depender de como o editor salvou o arquivo.
    if rows.len() > max_rows {
        return Err(err(starts[max_rows], 1, "Limite de linhas excedido."));
    }
    for (i, row) in rows.iter().enumerate() {
        if row.len() != columns {
            return Err(err(
                starts[i],
                row.len() + 1,
                "Quantidade de colunas incompatível com o formato oficial.",
            ));
        }
        for (j, value) in row.iter().enumerate() {
            if value.len() > 10_000 {
                return Err(err(starts[i], j + 1, "Célula excede o limite."));
            }
            if i > 0 && !safe(value) {
                return Err(err(
                    starts[i],
                    j + 1,
                    "Conteúdo executável ou fórmula não permitido.",
                ));
            }
        }
    }
    Ok((rows, starts))
}
fn fields() -> Vec<String> {
    HEADER.iter().map(|s| (*s).into()).collect()
}
fn row() -> Vec<String> {
    vec![String::new(); HEADER.len()]
}
pub(crate) fn version_and_data(input: &str) -> Option<(&'static str, &str)> {
    [FORMAT_VERSION, FORMAT_VERSION_WITH_INDEX]
        .into_iter()
        .find_map(|version| {
            input
                .strip_prefix(version)
                .and_then(|s| s.strip_prefix("\r\n").or_else(|| s.strip_prefix('\n')))
                .map(|data| (version, data))
        })
}

pub fn import_format(input: &str) -> Option<&'static str> {
    version_and_data(input.strip_prefix('\u{feff}').unwrap_or(input)).map(|(version, _)| version)
}

// Quantidades e preços são não negativos; portanto o primeiro serviço que
// ultrapassa o limite do total também identifica uma soma irrecuperável.
fn accumulate_service(
    total: ExactDecimal,
    line: &BudgetLine,
    row_number: usize,
) -> Result<ExactDecimal, CellError> {
    let amount = line
        .total()
        .map_err(|_| err(row_number, 17, "Total do serviço fora da escala admitida."))?;
    let accumulated = total
        .checked_add(amount.value())
        .and_then(Money::new)
        .map_err(|_| {
            err(
                row_number,
                17,
                "Total acumulado do orçamento fora da escala admitida.",
            )
        })?;
    Ok(accumulated.value())
}

pub fn export_csv(value: &BudgetRevision, locale: NumberLocale) -> Result<String, CellError> {
    if value.variations.len() > MAX_VARIATIONS || value.lines.len() > MAX_SERVICES {
        return Err(err(1, 1, "Limite de variações ou serviços excedido."));
    }
    let version = if value.status == BudgetState::Finalized
        || value
            .lines
            .iter()
            .any(|line| line.price_adjustment.is_some())
    {
        FORMAT_VERSION_WITH_INDEX
    } else {
        FORMAT_VERSION
    };
    let mut out = String::from(version);
    out.push_str("\r\n");
    csv_row(&fields(), &mut out);
    let mut meta = row();
    meta[0] = "META".into();
    meta[1] = value.budget_id.clone();
    meta[2] = value.revision.to_string();
    meta[3] = match value.status {
        BudgetState::Draft => "draft",
        BudgetState::Review => "review",
        BudgetState::Finalized => "finalized",
        BudgetState::Approved => "approved",
    }
    .into();
    meta[4] = value.responsible_id.to_string();
    export_row(&meta, &mut out, 3)?;
    for (index, v) in value.variations.iter().enumerate() {
        let mut r = row();
        r[0] = "VAR".into();
        r[5] = v.id.clone();
        r[6] = v.work_id.to_string();
        r[7] = v.scope.clone();
        export_row(&r, &mut out, 4 + index)?;
    }
    let mut position = 4 + value.variations.len();
    let mut accumulated = ExactDecimal::ZERO;
    for line in &value.lines {
        let mut r = row();
        r[0] = "ITEM".into();
        r[5] = line.variation_id.clone();
        r[8] = line.group.clone();
        r[9] = line.stage.clone();
        r[10] = line.substage.clone();
        r[11] = line.id.clone();
        r[12] = line.code.clone();
        r[13] = line.description.clone();
        r[14] = line.unit.to_string();
        r[15] = canonical_to_locale(line.quantity.to_string(), locale);
        r[16] = canonical_to_locale(line.price.to_string(), locale);
        r[17] = line.catalog_id.clone().unwrap_or_default();
        r[18] = line
            .catalog_edition
            .map(|v| v.to_string())
            .unwrap_or_default();
        export_row(&r, &mut out, position)?;
        accumulated = accumulate_service(accumulated, line, position)?;
        position += 1;
        if let Some(adjustment) = &line.price_adjustment {
            let mut r = row();
            r[0] = "PRICE_INDEX".into();
            r[1] = canonical_to_locale(adjustment.base_price.to_string(), locale);
            r[2] = canonical_to_locale(adjustment.previous_price.to_string(), locale);
            r[3] = adjustment.index.competence.clone();
            r[4] = adjustment.index.source.clone();
            r[11] = line.id.clone();
            r[16] = canonical_to_locale(adjustment.index.factor.to_string(), locale);
            export_row(&r, &mut out, position)?;
            position += 1;
        }
    }
    if let Some(schedule) = &value.schedule {
        let mut entry = row();
        entry[0] = "SCHEDULE".into();
        entry[1] = schedule.starts_on.to_string();
        entry[2] = schedule.deadline_days.to_string();
        entry[3] = match schedule.basis {
            PeriodBasis::Fixed30Days => "fixed_30_days",
            PeriodBasis::CivilMonths => "civil_months",
        }
        .into();
        export_row(&entry, &mut out, position)?;
        for (index, period) in schedule.periods.iter().enumerate() {
            let mut entry = row();
            entry[0] = "PERIOD".into();
            entry[5] = period.id.clone();
            entry[6] = period.position.to_string();
            entry[15] = canonical_to_locale(period.percentage.to_string(), locale);
            export_row(&entry, &mut out, position + 1 + index)?;
        }
    }
    // Conferir a segurança de cada célula primeiro preserva o endereço exato
    // do campo ofensivo. A validação estrutural segue obrigatória antes de
    // devolver qualquer arquivo, inclusive quando não há conteúdo executável.
    if !value.status.is_editable() && value.schedule.is_none() {
        return Err(err(3, 4, required_schedule(value.status)));
    }
    value.validate().map_err(|e| err(1, 1, &e.to_string()))?;
    if out.len() > MAX_BYTES {
        return Err(err(1, 1, "Exportação acima do limite de 8 MiB."));
    }
    Ok(out)
}
pub fn preview_import(input: &str, locale: NumberLocale) -> Result<BudgetRevision, CellError> {
    // A declaração de versão também integra o limite do arquivo recebido.
    if input.len() > MAX_BYTES {
        return Err(err(1, 1, "Arquivo acima do limite de 8 MiB."));
    }
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let (version, rest) =
        version_and_data(input).ok_or_else(|| err(1, 1, "Versão de formato não reconhecida."))?;
    let with_index = version == FORMAT_VERSION_WITH_INDEX;
    let max_records = if with_index {
        MAX_INDEXED_RECORDS
    } else {
        MAX_RECORDS
    };
    // A linha da versão foi removida antes de chamar o leitor de dados.
    // Ajuste o diagnóstico para corresponder à linha física do arquivo.
    let (data, starts) = parse_csv(rest, HEADER.len(), max_records).map_err(|mut error| {
        error.row += 1;
        error
    })?;
    let header = data
        .first()
        .ok_or_else(|| err(2, 1, "Cabeçalho oficial ausente."))?;
    if let Some(index) = header
        .iter()
        .zip(HEADER)
        .position(|(actual, expected)| actual.as_str() != *expected)
    {
        return Err(err(
            2,
            index + 1,
            "Cabeçalhos diferentes do formato oficial.",
        ));
    }
    let mut budget: Option<BudgetRevision> = None;
    let mut seen = BTreeSet::new();
    let mut adjustments = BTreeMap::new();
    for (index, r) in data.iter().enumerate().skip(1) {
        // A versão fica na primeira linha física, antes dos registros CSV.
        let num = starts[index] + 1;
        // O formato é versionado: dados em colunas reservadas não podem ser
        // descartados silenciosamente durante a prévia ou a confirmação.
        let used: &[usize] = match r[0].as_str() {
            "META" => &[0, 1, 2, 3, 4],
            "VAR" => &[0, 5, 6, 7],
            "ITEM" => &[0, 5, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18],
            "PRICE_INDEX" if with_index => &[0, 1, 2, 3, 4, 11, 16],
            "SCHEDULE" => &[0, 1, 2, 3],
            "PERIOD" => &[0, 5, 6, 15],
            _ => return Err(err(num, 1, "Tipo de registro não reconhecido.")),
        };
        for (column, value) in r.iter().enumerate() {
            if !value.is_empty() && !used.contains(&column) {
                return Err(err(
                    num,
                    column + 1,
                    "Coluna reservada deve permanecer vazia neste tipo de registro.",
                ));
            }
        }
        match r[0].as_str() {
            "META" => {
                if budget.is_some() {
                    return Err(err(num, 1, "Metadados duplicados."));
                }
                let revision = r[2].parse().map_err(|_| err(num, 3, "Revisão inválida."))?;
                let status = match r[3].as_str() {
                    "draft" => BudgetState::Draft,
                    "review" => BudgetState::Review,
                    "finalized" if with_index => BudgetState::Finalized,
                    "approved" => BudgetState::Approved,
                    _ => return Err(err(num, 4, "Estado inválido.")),
                };
                budget = Some(BudgetRevision {
                    budget_id: r[1].clone(),
                    revision,
                    status,
                    responsible_id: ActorId::from_str(&r[4])
                        .map_err(|_| err(num, 5, "Responsável inválido."))?,
                    variations: vec![],
                    lines: vec![],
                    schedule: None,
                });
            }
            "VAR" => {
                let b = budget
                    .as_mut()
                    .ok_or_else(|| err(num, 1, "Metadados precisam vir primeiro."))?;
                if b.variations.len() >= MAX_VARIATIONS {
                    return Err(err(num, 1, "Limite de variações excedido."));
                }
                if !seen.insert(r[5].clone()) {
                    return Err(err(num, 6, "Variação duplicada."));
                }
                b.variations.push(BudgetVariation {
                    id: r[5].clone(),
                    work_id: EntityId::from_str(&r[6])
                        .map_err(|_| err(num, 7, "Obra inválida."))?,
                    scope: r[7].clone(),
                });
            }
            "ITEM" => {
                let b = budget
                    .as_mut()
                    .ok_or_else(|| err(num, 1, "Metadados precisam vir primeiro."))?;
                if b.lines.len() >= MAX_SERVICES {
                    return Err(err(num, 1, "Limite de serviços excedido."));
                }
                let quantity: Quantity = locale_number(&r[15], locale, num, 16)?
                    .parse()
                    .map_err(|_| err(num, 16, "Quantidade fora da escala admitida."))?;
                let price: UnitPrice = locale_number(&r[16], locale, num, 17)?
                    .parse()
                    .map_err(|_| err(num, 17, "Preço fora da escala admitida."))?;
                b.lines.push(BudgetLine {
                    id: r[11].clone(),
                    variation_id: r[5].clone(),
                    group: r[8].clone(),
                    stage: r[9].clone(),
                    substage: r[10].clone(),
                    code: r[12].clone(),
                    description: r[13].clone(),
                    unit: MeasureUnit::from_str(&r[14])
                        .map_err(|_| err(num, 15, "Unidade desconhecida."))?,
                    quantity,
                    price,
                    catalog_id: (!r[17].is_empty()).then(|| r[17].clone()),
                    catalog_edition: if r[18].is_empty() {
                        None
                    } else {
                        Some(
                            r[18]
                                .parse()
                                .map_err(|_| err(num, 19, "Edição inválida."))?,
                        )
                    },
                    price_adjustment: None,
                });
            }
            "PRICE_INDEX" => {
                if budget.is_none() {
                    return Err(err(num, 1, "Metadados precisam vir primeiro."));
                }
                if !bounded(&r[11], 120) || adjustments.len() >= MAX_SERVICES {
                    return Err(err(
                        num,
                        12,
                        "Identificação ou limite de serviços inválido.",
                    ));
                }
                let adjustment = PriceAdjustment {
                    base_price: locale_number(&r[1], locale, num, 2)?
                        .parse()
                        .map_err(|_| err(num, 2, "Preço de origem inválido."))?,
                    previous_price: locale_number(&r[2], locale, num, 3)?
                        .parse()
                        .map_err(|_| err(num, 3, "Preço anterior inválido."))?,
                    index: PriceIndex {
                        source: r[4].clone(),
                        competence: r[3].clone(),
                        factor: locale_number(&r[16], locale, num, 17)?
                            .parse()
                            .map_err(|_| err(num, 17, "Fator inválido."))?,
                    },
                };
                adjustment
                    .adjusted_price()
                    .map_err(|_| err(num, 17, "Confira o preço, o índice e a competência."))?;
                if adjustments
                    .insert(r[11].clone(), (num, adjustment))
                    .is_some()
                {
                    return Err(err(num, 12, "Índice repetido para o mesmo serviço."));
                }
            }
            "SCHEDULE" => {
                let b = budget
                    .as_mut()
                    .ok_or_else(|| err(num, 1, "Metadados precisam vir primeiro."))?;
                if b.schedule.is_some() {
                    return Err(err(num, 1, "O cronograma foi declarado mais de uma vez."));
                }
                let basis = match r[3].as_str() {
                    "fixed_30_days" => PeriodBasis::Fixed30Days,
                    "civil_months" => PeriodBasis::CivilMonths,
                    _ => return Err(err(num, 4, "Base de calendário desconhecida.")),
                };
                b.schedule = Some(BudgetSchedule {
                    starts_on: CivilDate::from_str(&r[1])
                        .map_err(|_| err(num, 2, "Data de início inválida."))?,
                    deadline_days: r[2]
                        .parse()
                        .map_err(|_| err(num, 3, "Prazo em dias inválido."))?,
                    basis,
                    periods: vec![],
                });
            }
            "PERIOD" => {
                let b = budget
                    .as_mut()
                    .ok_or_else(|| err(num, 1, "Metadados precisam vir primeiro."))?;
                let schedule = b
                    .schedule
                    .as_mut()
                    .ok_or_else(|| err(num, 1, "Declare o cronograma antes de seus períodos."))?;
                if schedule.periods.len() >= MAX_PERIODS {
                    return Err(err(num, 1, "Limite de períodos excedido."));
                }
                let percentage: Percent = locale_number(&r[15], locale, num, 16)?
                    .parse()
                    .map_err(|_| err(num, 16, "Percentual de período inválido."))?;
                schedule.periods.push(SchedulePeriod {
                    id: r[5].clone(),
                    position: r[6]
                        .parse()
                        .map_err(|_| err(num, 7, "Posição de período inválida."))?,
                    percentage,
                });
            }
            _ => return Err(err(num, 1, "Tipo de registro não reconhecido.")),
        }
    }
    let mut result = budget.ok_or_else(|| err(3, 1, "Metadados ausentes."))?;
    for line in &mut result.lines {
        if let Some((num, adjustment)) = adjustments.remove(&line.id) {
            if adjustment.adjusted_price() != Ok(line.price) {
                return Err(err(num, 17, "Índice não corresponde ao preço adotado."));
            }
            line.price_adjustment = Some(adjustment);
        }
    }
    if let Some((num, _)) = adjustments.values().next() {
        return Err(err(*num, 12, "Serviço do índice não encontrado."));
    }
    // Os tipos numéricos e o formato já foram conferidos em todas as células.
    // Agora localizar a primeira falha estrutural na linha física do CSV, em vez
    // de atribuir toda falha de uma importação extensa aos metadados da linha 3.
    let mut service_ids = BTreeSet::new();
    let mut variation_scopes = BTreeSet::new();
    let mut period_ids = BTreeSet::new();
    let mut period_positions = BTreeMap::new();
    let mut accumulated = ExactDecimal::ZERO;
    let mut service_rows = result.lines.iter();
    let mut variation_rows = result.variations.iter();
    let variation_ids: BTreeSet<_> = result.variations.iter().map(|v| v.id.as_str()).collect();
    for (index, fields) in data.iter().enumerate().skip(1) {
        let row_number = starts[index] + 1;
        match fields[0].as_str() {
            "META" => {
                if !bounded(&fields[1], 120) {
                    return Err(err(row_number, 2, "Identificação do orçamento inválida."));
                }
                if result.revision == 0 {
                    return Err(err(row_number, 3, "A revisão precisa ser positiva."));
                }
            }
            "VAR" => {
                if !bounded(&fields[5], 120) {
                    return Err(err(row_number, 6, "Identificação da variação inválida."));
                }
                if !bounded(&fields[7], 500) {
                    return Err(err(row_number, 8, "Escopo da variação inválido."));
                }
                let variation = variation_rows
                    .next()
                    .ok_or_else(|| err(row_number, 1, "Variação ausente."))?;
                if !variation_scopes.insert((variation.work_id, variation.scope.as_str())) {
                    return Err(err(
                        row_number,
                        8,
                        "Obra e escopo repetidos em outra variação.",
                    ));
                }
            }
            "ITEM" => {
                // A avaliação monetária é identificada pela célula real, mesmo
                // quando há milhares de serviços antes da linha defeituosa.
                let line = service_rows
                    .next()
                    .ok_or_else(|| err(row_number, 1, "Serviço ausente."))?;
                accumulated = accumulate_service(accumulated, line, row_number)?;
                for (column, limit) in [
                    (9, 160),
                    (10, 160),
                    (11, 160),
                    (12, 120),
                    (13, 80),
                    (14, 800),
                ] {
                    if !bounded(&fields[column - 1], limit) {
                        return Err(err(
                            row_number,
                            column,
                            "Campo obrigatório ou tamanho inválido.",
                        ));
                    }
                }
                if !service_ids.insert(fields[11].as_str()) {
                    return Err(err(row_number, 12, "Identificador de serviço repetido."));
                }
                if !variation_ids.contains(fields[5].as_str()) {
                    return Err(err(row_number, 6, "Variação do serviço não encontrada."));
                }
                if fields[17].is_empty() != fields[18].is_empty() {
                    return Err(err(
                        row_number,
                        if fields[17].is_empty() { 18 } else { 19 },
                        "Informe catálogo e edição juntos, ou deixe ambos vazios.",
                    ));
                }
                if !fields[17].is_empty() && !bounded(&fields[17], 128) {
                    return Err(err(row_number, 18, "Identificação do catálogo inválida."));
                }
                if fields[18].parse::<u32>() == Ok(0) {
                    return Err(err(
                        row_number,
                        19,
                        "A edição do catálogo precisa ser positiva.",
                    ));
                }
            }
            "SCHEDULE" => {
                if result
                    .schedule
                    .as_ref()
                    .is_some_and(|schedule| schedule.deadline_days == 0)
                {
                    return Err(err(row_number, 3, "O prazo deve ser positivo."));
                }
            }
            "PERIOD" => {
                if !bounded(&fields[5], 128) {
                    return Err(err(row_number, 6, "Identificação do período inválida."));
                }
                if !period_ids.insert(fields[5].as_str()) {
                    return Err(err(row_number, 6, "Identificador de período repetido."));
                }
                let position = fields[6]
                    .parse::<u32>()
                    .map_err(|_| err(row_number, 7, "Posição de período inválida."))?;
                if period_positions.insert(position, row_number).is_some() {
                    return Err(err(row_number, 7, "Posição de período repetida."));
                }
            }
            _ => {}
        }
    }
    for (expected, (position, row_number)) in period_positions.iter().enumerate() {
        if *position != expected as u32 {
            return Err(err(
                *row_number,
                7,
                "O cronograma deve usar posições consecutivas a partir de zero.",
            ));
        }
    }
    if let Some(schedule) = &result.schedule {
        let schedule_row = data
            .iter()
            .enumerate()
            .find(|(_, fields)| fields[0] == "SCHEDULE")
            .map(|(index, _)| starts[index] + 1)
            .unwrap_or(3);
        if schedule.periods.is_empty() {
            return Err(err(schedule_row, 1, "O cronograma precisa de períodos."));
        }
        if !schedule.matches_fixed_period_count() {
            return Err(err(
                schedule_row,
                3,
                "O prazo deve corresponder à quantidade de períodos de 30 dias.",
            ));
        }
        if !schedule.matches_period_count() {
            return Err(err(
                schedule_row,
                3,
                "O prazo e a quantidade de meses civis devem ser compatíveis.",
            ));
        }
        // Datas, prazo, identificação e sequência já foram verificadas.
        // A inconsistência residual do rateio pertence ao percentual
        // do último período, não aos metadados da linha 3.
        if schedule.validate().is_err() {
            let last_period_row = data
                .iter()
                .enumerate()
                .rfind(|(_, fields)| fields[0] == "PERIOD")
                .map(|(index, _)| starts[index] + 1)
                .unwrap_or(schedule_row);
            return Err(err(
                last_period_row,
                16,
                "A soma dos períodos deve ser 100%.",
            ));
        }
    }
    if !result.status.is_editable() && result.schedule.is_none() {
        return Err(err(3, 4, required_schedule(result.status)));
    }
    result.validate().map_err(|e| err(3, 1, &e.to_string()))?;
    result.summarize().map_err(|e| err(3, 1, &e.to_string()))?;
    Ok(result)
}

fn required_schedule(status: BudgetState) -> &'static str {
    if status == BudgetState::Approved {
        "Orçamento aprovado exige cronograma."
    } else {
        "Orçamento finalizado exige cronograma."
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImportDifference {
    pub included: usize,
    pub changed: usize,
    pub removed: usize,
}
pub fn compare(existing: &BudgetRevision, incoming: &BudgetRevision) -> ImportDifference {
    let old: std::collections::BTreeMap<_, _> = existing.lines.iter().map(|l| (&l.id, l)).collect();
    let new: std::collections::BTreeMap<_, _> = incoming.lines.iter().map(|l| (&l.id, l)).collect();
    ImportDifference {
        included: new.keys().filter(|id| !old.contains_key(*id)).count(),
        changed: new
            .iter()
            .filter(|(id, line)| old.get(*id).is_some_and(|other| *other != **line))
            .count(),
        removed: old.keys().filter(|id| !new.contains_key(*id)).count(),
    }
}
/// Amostra limitada para comparação humana. A contagem inclui todas as linhas;
/// somente os detalhes são limitados para evitar respostas enormes com 10 mil itens.
pub const MAX_IMPORT_CHANGE_DETAILS: usize = 30;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImportLineChange {
    pub id: String,
    pub kind: &'static str,
    pub fields: Vec<&'static str>,
    pub before: Option<BudgetLine>,
    pub after: Option<BudgetLine>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImportLineChanges {
    pub records: Vec<ImportLineChange>,
    pub omitted: usize,
    pub changed_metadata: Vec<&'static str>,
    pub variations_included: usize,
    pub variations_changed: usize,
    pub variations_removed: usize,
    pub previous_schedule: Option<BudgetSchedule>,
    pub imported_schedule: Option<BudgetSchedule>,
}

/// Compara uma importação com a revisão existente sem modificar nenhuma delas.
/// O conjunto é ordenado pelo identificador estável, não pela ordem no arquivo.
pub fn compare_details(
    existing: Option<&BudgetRevision>,
    incoming: &BudgetRevision,
) -> ImportLineChanges {
    compare_details_page(existing, incoming, 1)
}

/// A página usa a mesma ordenação estável e conta todas as diferenças.
/// Apenas os registros da janela solicitada são clonados.
pub fn compare_details_page(
    existing: Option<&BudgetRevision>,
    incoming: &BudgetRevision,
    page: usize,
) -> ImportLineChanges {
    let offset = page
        .saturating_sub(1)
        .saturating_mul(MAX_IMPORT_CHANGE_DETAILS);
    let old: std::collections::BTreeMap<_, _> = existing
        .into_iter()
        .flat_map(|budget| budget.lines.iter())
        .map(|line| (&line.id, line))
        .collect();
    let new: std::collections::BTreeMap<_, _> =
        incoming.lines.iter().map(|line| (&line.id, line)).collect();
    let keys: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
    let mut records = Vec::new();
    let mut total = 0_usize;
    for key in keys {
        let before = old.get(key).copied();
        let after = new.get(key).copied();
        if before == after {
            continue;
        }
        total += 1;
        if total <= offset || records.len() >= MAX_IMPORT_CHANGE_DETAILS {
            continue;
        }
        let (kind, fields) = match (before, after) {
            (None, Some(_)) => ("included", Vec::new()),
            (Some(_), None) => ("removed", Vec::new()),
            (Some(a), Some(b)) => {
                let mut fields = Vec::new();
                if a.variation_id != b.variation_id {
                    fields.push("variação");
                }
                if a.group != b.group {
                    fields.push("grupo");
                }
                if a.stage != b.stage {
                    fields.push("etapa");
                }
                if a.substage != b.substage {
                    fields.push("subetapa");
                }
                if a.code != b.code {
                    fields.push("código");
                }
                if a.description != b.description {
                    fields.push("descrição");
                }
                if a.unit != b.unit {
                    fields.push("unidade");
                }
                if a.quantity != b.quantity {
                    fields.push("quantidade");
                }
                if a.price != b.price {
                    fields.push("preço");
                }
                if a.catalog_id != b.catalog_id {
                    fields.push("catálogo");
                }
                if a.catalog_edition != b.catalog_edition {
                    fields.push("edição");
                }
                if a.price_adjustment != b.price_adjustment {
                    fields.push("memória de atualização do preço");
                }
                ("changed", fields)
            }
            (None, None) => continue,
        };
        records.push(ImportLineChange {
            id: key.clone(),
            kind,
            fields,
            before: before.cloned(),
            after: after.cloned(),
        });
    }
    // As diferenças estruturais também afetam o aceite: não se limitam
    // aos serviços. Compare sem depender da ordem no arquivo importado.
    let previous_variations: std::collections::BTreeMap<_, _> = existing
        .into_iter()
        .flat_map(|budget| budget.variations.iter())
        .map(|variation| (&variation.id, variation))
        .collect();
    let imported_variations: std::collections::BTreeMap<_, _> = incoming
        .variations
        .iter()
        .map(|variation| (&variation.id, variation))
        .collect();
    let mut changed_metadata = Vec::new();
    if let Some(previous) = existing {
        if previous.budget_id != incoming.budget_id {
            changed_metadata.push("identificação do orçamento");
        }
        if previous.revision != incoming.revision {
            changed_metadata.push("revisão");
        }
        if previous.status != incoming.status {
            changed_metadata.push("estado");
        }
        if previous.responsible_id != incoming.responsible_id {
            changed_metadata.push("responsável");
        }
    }
    ImportLineChanges {
        omitted: total.saturating_sub(records.len()),
        records,
        changed_metadata,
        variations_included: imported_variations
            .keys()
            .filter(|id| !previous_variations.contains_key(*id))
            .count(),
        variations_changed: imported_variations
            .iter()
            .filter(|(id, variation)| {
                previous_variations
                    .get(*id)
                    .is_some_and(|previous| *previous != **variation)
            })
            .count(),
        variations_removed: previous_variations
            .keys()
            .filter(|id| !imported_variations.contains_key(*id))
            .count(),
        previous_schedule: existing.and_then(|budget| budget.schedule.clone()),
        imported_schedule: incoming.schedule.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budgets::{BudgetLine, BudgetState, BudgetVariation};
    fn sample(n: usize) -> BudgetRevision {
        let mut v = BudgetRevision {
            budget_id: "Teste CSV".into(),
            revision: 3,
            status: BudgetState::Review,
            responsible_id: format!("{:032x}", 1_u8).parse().unwrap(),
            variations: vec![BudgetVariation {
                id: "v1".into(),
                work_id: format!("{:032x}", 2_u8).parse().unwrap(),
                scope: "Obra fictícia".into(),
            }],
            lines: vec![],
            schedule: None,
        };
        for i in 0..n {
            v.lines.push(BudgetLine {
                id: format!("item-{i}"),
                variation_id: "v1".into(),
                group: "Pavimento".into(),
                stage: "Revestimento".into(),
                substage: "Preparação".into(),
                code: format!("C-{i}"),
                description: "Descrição técnica".into(),
                unit: MeasureUnit::SquareMetre,
                quantity: "1234.56".parse().unwrap(),
                price: "78.90".parse().unwrap(),
                catalog_id: Some("ref-2021".into()),
                catalog_edition: Some(3),
                price_adjustment: None,
            });
        }
        v
    }
    #[test]
    fn accumulated_total_overflow_reports_last_service_on_import_and_export() {
        let original = sample(10_000);
        let csv = export_csv(&original, NumberLocale::Canonical).unwrap();
        let (mut records, _) = parse_csv(
            csv.strip_prefix(FORMAT_VERSION)
                .unwrap()
                .strip_prefix("\r\n")
                .unwrap(),
            HEADER.len(),
            MAX_RECORDS,
        )
        .unwrap();
        let last = records.len() - 1;
        for index in [3, last] {
            records[index][15] = "100000".into();
            records[index][16] = "6000000000000".into();
        }
        let mut invalid = format!("{FORMAT_VERSION}\r\n");
        for record in &records {
            csv_row(record, &mut invalid);
        }
        let error = preview_import(&invalid, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 17));
        assert!(error.cause.contains("acumulado"));

        let xlsx = crate::budget_xlsx::export_from_csv(&invalid, NumberLocale::Canonical).unwrap();
        let error = crate::budget_xlsx::preview_import(&xlsx).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 17));
        assert!(error.cause.contains("acumulado"));

        let mut excessive = original;
        for index in [0, 9_999] {
            excessive.lines[index].quantity = "100000".parse().unwrap();
            excessive.lines[index].price = "6000000000000".parse().unwrap();
            assert!(excessive.lines[index].total().is_ok());
        }
        let error = export_csv(&excessive, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 17));
        assert!(error.cause.contains("acumulado"));
    }

    #[test]
    fn import_reports_invalid_catalog_identifier_at_last_service_cell() {
        let csv = export_csv(&sample(10_000), NumberLocale::Canonical).unwrap();
        let last = csv.rfind("ref-2021").unwrap();
        let mut invalid = csv.clone();
        invalid.replace_range(last..last + "ref-2021".len(), &"a".repeat(129));
        let error = preview_import(&invalid, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 18));
    }

    #[test]
    fn import_bounds_include_schedule_and_reject_excess_at_the_actual_record() {
        assert_eq!(MAX_RECORDS, 110_503);
        let mut original = sample(1);
        original.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                300_000,
                PeriodBasis::Fixed30Days,
                10_000,
            )
            .unwrap(),
        );
        let mut csv = export_csv(&original, NumberLocale::Canonical).unwrap();
        assert_eq!(
            preview_import(&csv, NumberLocale::Canonical).unwrap(),
            original
        );
        let mut extra = row();
        extra[0] = "PERIOD".into();
        extra[5] = "extra".into();
        extra[6] = "10000".into();
        extra[15] = "0".into();
        let extra_row = csv.lines().count() + 1;
        csv_row(&extra, &mut csv);
        let error = preview_import(&csv, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (extra_row, 1));
        assert!(error.cause.contains("períodos"));
    }

    #[test]
    fn detailed_comparison_preserves_original_and_identifies_changed_fields() {
        let original = sample(3);
        let mut incoming = original.clone();
        incoming.lines[0].quantity = "2345.67".parse().unwrap();
        incoming.lines[0].description = "Nova descrição".into();
        incoming.lines.remove(1);
        incoming.lines.push(BudgetLine {
            id: "novo-servico".into(),
            ..original.lines[2].clone()
        });
        let comparison = compare_details(Some(&original), &incoming);
        assert_eq!(comparison.omitted, 0);
        assert_eq!(comparison.records.len(), 3);
        let changed = comparison
            .records
            .iter()
            .find(|row| row.id == "item-0")
            .unwrap();
        assert_eq!(changed.kind, "changed");
        assert_eq!(changed.fields, vec!["descrição", "quantidade"]);
        assert_eq!(changed.before.as_ref().unwrap(), &original.lines[0]);
        assert_eq!(changed.after.as_ref().unwrap(), &incoming.lines[0]);
        assert!(
            comparison
                .records
                .iter()
                .any(|row| row.id == "item-1" && row.kind == "removed")
        );
        assert!(
            comparison
                .records
                .iter()
                .any(|row| row.id == "novo-servico" && row.kind == "included")
        );
        assert_eq!(original.lines.len(), 3);
    }

    #[test]
    fn detailed_comparison_detects_variations_schedule_and_revision_metadata() {
        let mut previous = sample(2);
        previous.variations.push(BudgetVariation {
            id: "sem-servicos".into(),
            work_id: format!("{:032x}", 3_u8).parse().unwrap(),
            scope: "Frente sem serviços".into(),
        });
        previous.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                60,
                PeriodBasis::CivilMonths,
                2,
            )
            .unwrap(),
        );
        let mut imported = previous.clone();
        imported.revision += 1;
        imported.variations[0].scope = "Frente revisada".into();
        imported.variations.remove(1);
        imported.variations.push(BudgetVariation {
            id: "nova-frente".into(),
            work_id: format!("{:032x}", 4_u8).parse().unwrap(),
            scope: "Nova frente".into(),
        });
        imported.schedule.as_mut().unwrap().deadline_days = 90;

        let delta = compare_details(Some(&previous), &imported);
        assert_eq!(delta.records.len(), 0);
        assert_eq!(delta.changed_metadata, vec!["revisão"]);
        assert_eq!(
            (
                delta.variations_included,
                delta.variations_changed,
                delta.variations_removed
            ),
            (1, 1, 1)
        );
        assert_eq!(delta.previous_schedule, previous.schedule);
        assert_eq!(delta.imported_schedule, imported.schedule);
    }

    #[test]
    fn new_budget_preview_reports_structure_without_inventing_previous_schedule() {
        let mut imported = sample(10_000);
        imported.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                30,
                PeriodBasis::Fixed30Days,
                1,
            )
            .unwrap(),
        );
        let delta = compare_details(None, &imported);
        assert_eq!(delta.variations_included, 1);
        assert_eq!(delta.variations_changed, 0);
        assert_eq!(delta.variations_removed, 0);
        assert!(delta.changed_metadata.is_empty());
        assert!(delta.previous_schedule.is_none());
        assert_eq!(delta.imported_schedule, imported.schedule);
        assert_eq!(delta.omitted, 10_000 - MAX_IMPORT_CHANGE_DETAILS);
    }
    #[test]
    fn detailed_comparison_limits_display_but_counts_ten_thousand_services() {
        let incoming = sample(10_000);
        let comparison = compare_details(None, &incoming);
        assert_eq!(comparison.records.len(), MAX_IMPORT_CHANGE_DETAILS);
        assert_eq!(comparison.omitted, 10_000 - MAX_IMPORT_CHANGE_DETAILS);
        assert!(comparison.records.iter().all(|row| row.kind == "included"));
    }
    #[test]
    fn comparison_pages_reach_every_change_without_overlap() {
        let incoming = sample(10_000);
        let mut seen = BTreeSet::new();
        for page in 1..=10_000_usize.div_ceil(MAX_IMPORT_CHANGE_DETAILS) {
            let details = compare_details_page(None, &incoming, page);
            assert_eq!(details.omitted + details.records.len(), 10_000);
            for item in details.records {
                assert!(seen.insert(item.id));
            }
        }
        assert_eq!(seen.len(), 10_000);
        assert!(
            compare_details_page(None, &incoming, usize::MAX)
                .records
                .is_empty()
        );
        assert_eq!(
            compare_details_page(None, &incoming, 0),
            compare_details(None, &incoming)
        );
    }
    #[test]
    fn export_row_enforces_exact_encoded_byte_limit_before_append() {
        let cells = vec!["a;\"é".to_owned(), "fim".to_owned()];
        let mut encoded = String::new();
        csv_row(&cells, &mut encoded);
        let mut out = "x".repeat(MAX_BYTES - encoded.len());
        export_row(&cells, &mut out, 5).unwrap();
        assert_eq!(out.len(), MAX_BYTES);
        assert!(out.ends_with(&encoded));

        let error = export_row(&cells, &mut out, 6).unwrap_err();
        assert_eq!((error.row, error.column), (6, 1));
        assert_eq!(out.len(), MAX_BYTES);
        assert!(out.ends_with(&encoded));

        let mut empty = String::new();
        let error = export_row(&["x".repeat(10_001)], &mut empty, 7).unwrap_err();
        assert_eq!((error.row, error.column), (7, 1));
        assert!(empty.is_empty());
    }

    #[test]
    fn export_rejects_oversized_ten_thousand_service_budget() {
        let mut original = sample(10_000);
        for line in &mut original.lines {
            line.description = "a".repeat(800);
        }
        let error = export_csv(&original, NumberLocale::Canonical).unwrap_err();
        assert!(error.row > 5 && error.row <= 10_004);
        assert_eq!(error.column, 1);
        assert_eq!(error.cause, "Exportação acima do limite de 8 MiB.");
    }

    #[test]
    fn version_header_counts_toward_total_input_size() {
        let oversized = format!("{FORMAT_VERSION}\n{}", "x".repeat(MAX_BYTES));
        let error = preview_import(&oversized, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (1, 1));
        assert_eq!(error.cause, "Arquivo acima do limite de 8 MiB.");
    }

    #[test]
    fn approved_budget_without_schedule_reports_status_cell() {
        let mut original = sample(1);
        let csv = export_csv(&original, NumberLocale::Canonical).unwrap();
        let approved = csv.replacen(";review;", ";approved;", 1);
        let error = preview_import(&approved, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (3, 4));
        assert_eq!(error.cause, "Orçamento aprovado exige cronograma.");

        original.status = BudgetState::Approved;
        let error = export_csv(&original, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (3, 4));
        assert_eq!(error.cause, "Orçamento aprovado exige cronograma.");
    }

    #[test]
    fn schedule_survives_csv_roundtrip() {
        let mut original = sample(3);
        original.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                90,
                PeriodBasis::CivilMonths,
                3,
            )
            .unwrap(),
        );
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        assert!(csv.contains("SCHEDULE;2026-11-01;90;civil_months"));
        assert_eq!(preview_import(&csv, NumberLocale::PtBr).unwrap(), original);
        let inconsistent = csv.replacen("SCHEDULE;2026-11-01;90;", "SCHEDULE;2026-11-01;93;", 1);
        let error = preview_import(&inconsistent, NumberLocale::PtBr).unwrap_err();
        assert_eq!(error.column, 3);
        assert!(error.cause.contains("meses civis"));
    }
    #[test]
    fn formula_in_export_is_rejected_before_worksheet_open() {
        let mut original = sample(1);
        original.lines[0].description = "=HYPERLINK(1)".into();
        let error = export_csv(&original, NumberLocale::PtBr).unwrap_err();
        assert_eq!(error.column, 14);
    }
    #[test]
    fn brazilian_number_and_10000_services_roundtrip() {
        let original = sample(10_000);
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        assert!(csv.contains("1234,56") && csv.contains("78,900000"));
        let imported = preview_import(&csv, NumberLocale::PtBr).unwrap();
        assert_eq!(imported, original);
        assert_eq!(compare(&original, &imported).changed, 0);
    }
    #[test]
    fn xlsx_export_of_valid_budget_preserves_ten_thousand_service_rows() {
        let original = sample(10_000);
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        let bytes = crate::budget_xlsx::export_from_csv(&csv, NumberLocale::PtBr).unwrap();
        let content = String::from_utf8_lossy(&bytes);
        assert_eq!(content.matches(">ITEM</t>").count(), 10_000);
        assert!(content.contains(">item-9999</t>"));
        assert!(content.contains(">1234,56</t>"));
        assert!(content.contains(">78,900000</t>"));
        assert!(content.contains(">ref-2021</t>"));
        let (imported, locale) = crate::budget_xlsx::preview_import_with_locale(&bytes).unwrap();
        assert_eq!(locale, NumberLocale::PtBr);
        assert_eq!(compare(&original, &imported).changed, 0);
        assert_eq!(export_csv(&imported, NumberLocale::PtBr).unwrap(), csv);

        let compressed = crate::budget_xlsx::recompress_for_test(&bytes);
        assert!(compressed.len() < bytes.len());
        let (imported, locale) =
            crate::budget_xlsx::preview_import_with_locale(&compressed).unwrap();
        assert_eq!(locale, NumberLocale::PtBr);
        assert_eq!(compare(&original, &imported).changed, 0);
        assert_eq!(export_csv(&imported, NumberLocale::PtBr).unwrap(), csv);
    }
    #[test]
    fn a_single_invalid_cell_rejects_entire_batch() {
        let csv = export_csv(&sample(2), NumberLocale::PtBr).unwrap();
        let invalid = csv.replacen("1234,56", "1.23,456", 1);
        let error = preview_import(&invalid, NumberLocale::PtBr).unwrap_err();
        assert_eq!(error.column, 16);
        assert!(error.row >= 5);
        let formula = csv.replacen(
            "Descrição técnica",
            "=HYPERLINK(\\\"https://example.org\\\")",
            1,
        );
        assert!(preview_import(&formula, NumberLocale::PtBr).is_err());
    }
    #[test]
    fn hidden_formula_prefixes_are_rejected_in_both_directions() {
        let original = sample(1);
        let clean = export_csv(&original, NumberLocale::PtBr).unwrap();
        for prefix in [
            " ", "\t", "\u{feff}", "\u{200b}", "\u{200c}", "\u{200d}", "\u{200e}", "\u{202e}",
            "\u{2060}", "\u{2066}", "\u{00a0}",
        ] {
            let attack = format!("{prefix}=HYPERLINK(1)");
            let mut outgoing = original.clone();
            outgoing.lines[0].description = attack.clone();
            // A validação do orçamento pode recusar o texto antes de
            // materializar a linha CSV, portanto a coluna ainda não existe.
            assert!(export_csv(&outgoing, NumberLocale::PtBr).is_err());
            let incoming = clean.replacen("Descrição técnica", &attack, 1);
            assert_eq!(
                preview_import(&incoming, NumberLocale::PtBr)
                    .unwrap_err()
                    .column,
                14
            );
        }
        let mut benign = original.clone();
        benign.lines[0].description = "Materiais   conferidos".into();
        assert_eq!(
            preview_import(
                &export_csv(&benign, NumberLocale::PtBr).unwrap(),
                NumberLocale::PtBr
            )
            .unwrap(),
            benign
        );
    }
    #[test]
    fn fullwidth_formula_prefixes_are_rejected_before_spreadsheet_open() {
        let original = sample(1);
        let clean = export_csv(&original, NumberLocale::Canonical).unwrap();
        for symbol in ['＝', '＋', '－', '＠'] {
            let attack = format!(" {symbol}HYPERLINK(1)");
            assert!(!safe(&attack));
            let mut outgoing = original.clone();
            outgoing.lines[0].description = attack.clone();
            assert!(outgoing.validate().is_err());
            assert!(export_csv(&outgoing, NumberLocale::Canonical).is_err());
            let incoming = clean.replacen("Descrição técnica", &attack, 1);
            let error = preview_import(&incoming, NumberLocale::Canonical).unwrap_err();
            assert_eq!((error.row, error.column), (5, 14));
            let error = crate::budget_xlsx::export_from_csv(&incoming, NumberLocale::Canonical)
                .unwrap_err();
            assert_eq!(error.column, 14);
        }
        assert!(safe("Descrição técnica ＋ material"));
    }
    #[test]
    fn formula_masked_inside_description_is_rejected() {
        let mut original = sample(1);
        for hidden in [
            '\u{00ad}', '\u{034f}', '\u{061c}', '\u{180e}', '\u{200c}', '\u{200d}', '\u{200f}',
            '\u{202a}', '\u{2061}', '\u{2064}', '\u{2069}',
        ] {
            original.lines[0].description = format!("Mobilização{hidden} administrativa");
            assert!(export_csv(&original, NumberLocale::Canonical).is_err());
        }
    }
    #[test]
    fn xml_noncharacters_cannot_enter_a_budget_through_csv_or_domain() {
        let mut original = sample(1);
        let clean = export_csv(&original, NumberLocale::Canonical).unwrap();
        // XML 1.0 cannot represent these scalars, even as numeric references.
        // A valid budget must be transportable in both official formats.
        for invalid in ['\u{fffe}', '\u{ffff}'] {
            let description = format!("Descrição{invalid} técnica");
            assert!(!safe(&description));
            original.lines[0].description = description.clone();
            assert!(original.validate().is_err());
            let error = export_csv(&original, NumberLocale::Canonical).unwrap_err();
            assert_eq!((error.row, error.column), (5, 14));
            let incoming = clean.replacen("Descrição técnica", &description, 1);
            let error = preview_import(&incoming, NumberLocale::Canonical).unwrap_err();
            assert_eq!((error.row, error.column), (5, 14));
        }
        original.lines[0].description = "Descrição técnica Ω".into();
        let csv = export_csv(&original, NumberLocale::Canonical).unwrap();
        let xlsx = crate::budget_xlsx::export_from_csv(&csv, NumberLocale::Canonical).unwrap();
        assert_eq!(crate::budget_xlsx::preview_import(&xlsx).unwrap(), original);
    }
    #[test]
    fn malformed_last_service_rejects_ten_thousand_line_batch() {
        let original = sample(10_000);
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        let corrupted = csv.replacen("C-9999", "=1+1", 1);
        let error = preview_import(&corrupted, NumberLocale::PtBr).unwrap_err();
        assert_eq!(error.column, 13);
        assert_eq!(error.row, 10_004);
        // A prévia não expõe nenhum subconjunto como importação válida.
        assert!(preview_import(&corrupted, NumberLocale::PtBr).is_err());
    }
    #[test]
    fn structural_errors_report_actual_cells_in_ten_thousand_row_import() {
        let original = sample(10_000);
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        let duplicated_id = csv.replacen("item-9999;C-9999", "item-0;C-9999", 1);
        assert_ne!(duplicated_id, csv);
        let error = preview_import(&duplicated_id, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 12));
        assert!(error.cause.contains("repetido"));

        let without_edition = csv.replacen(";ref-2021;3\r\n", ";ref-2021;\r\n", 1);
        assert_ne!(without_edition, csv);
        let error = preview_import(&without_edition, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (5, 19));

        let missing_variation = csv.replacen(
            "ITEM;;;;;v1;;;Pavimento",
            "ITEM;;;;;v-inexistente;;;Pavimento",
            1,
        );
        assert_ne!(missing_variation, csv);
        let error = preview_import(&missing_variation, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (5, 6));
    }
    #[test]
    fn import_identifies_header_and_noncanonical_zero_edition_cells() {
        let csv = export_csv(&sample(10_000), NumberLocale::Canonical).unwrap();
        let invalid_header = csv.replacen(";quantidade;preco;", ";quantidade;valor;", 1);
        let error = preview_import(&invalid_header, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (2, 17));

        let last = csv.rfind(";ref-2021;3").unwrap();
        let mut invalid_edition = csv;
        invalid_edition.replace_range(last..last + ";ref-2021;3".len(), ";ref-2021;00");
        let error = preview_import(&invalid_edition, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 19));
        assert!(error.cause.contains("positiva"));
    }

    #[test]
    fn equivalent_work_uuid_formats_report_duplicate_variation_scope() {
        let mut csv = export_csv(&sample(1), NumberLocale::Canonical).unwrap();
        let mut variation = row();
        variation[0] = "VAR".into();
        variation[5] = "v2".into();
        variation[6] = "00000000000000000000000000000002".into();
        variation[7] = "Obra fictícia".into();
        // O exportador usa a representação canônica do UUID com hífens.
        assert!(csv.contains("00000000-0000-0000-0000-000000000002"));
        csv_row(&variation, &mut csv);
        let error = preview_import(&csv, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (6, 8));
        assert!(error.cause.contains("repetidos"));
    }

    #[test]
    fn unused_columns_cannot_silently_discard_imported_values() {
        let csv = export_csv(&sample(10_000), NumberLocale::Canonical).unwrap();
        assert!(preview_import(&csv, NumberLocale::Canonical).is_ok());
        let mut rows: Vec<_> = csv.lines().collect();
        let last = rows.pop().unwrap();
        let corrupted = last.replacen("ITEM;", "ITEM;valor-ignorado", 1);
        assert_ne!(last, corrupted);
        rows.push(&corrupted);
        let error = preview_import(&rows.join("\n"), NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 2));
        assert!(error.cause.contains("Coluna reservada"));
    }

    #[test]
    fn oversized_record_is_rejected_before_accumulating_cells() {
        let excessive_columns = format!("a;b\n{}", ";".repeat(MAX_BYTES - 4));
        let error = parse_csv(&excessive_columns, 2, 10).unwrap_err();
        assert_eq!((error.row, error.column), (2, 3));
        let excessive_cell = format!("a;b\nx;\"{}\"", "á".repeat(5_001));
        let error = parse_csv(&excessive_cell, 2, 10).unwrap_err();
        assert_eq!((error.row, error.column), (2, 2));
        assert!(error.cause.contains("Célula excede"));
        let valid = format!("a;b\nx;{}", "á".repeat(5_000));
        assert!(parse_csv(&valid, 2, 10).is_ok());
    }

    #[test]
    fn truncated_record_reports_first_missing_column() {
        for ending in ["", "\n", "\r\n"] {
            let input = format!("a;b;c\r\nx;{ending}");
            let error = parse_csv(&input, 3, 10).unwrap_err();
            assert_eq!((error.row, error.column), (2, 3));

            let input = format!("a;b;c\r\nx{ending}");
            let error = parse_csv(&input, 3, 10).unwrap_err();
            assert_eq!((error.row, error.column), (2, 2));
        }
        assert!(parse_csv("a;b;c\r\nx;;", 3, 10).is_ok());
    }

    #[test]
    fn row_limit_applies_to_final_record_without_newline() {
        // Um registro final sem LF era aceito apesar de ultrapassar max_rows.
        let without_newline = "codigo;descricao\nA;regular";
        let error = parse_csv(without_newline, 2, 1).unwrap_err();
        assert_eq!(error.row, 2);
        assert_eq!(error.column, 1);
        assert!(error.cause.contains("Limite de linhas"));

        for ending in ["\n", "\r\n"] {
            let with_newline = format!("{without_newline}{ending}");
            let error = parse_csv(&with_newline, 2, 1).unwrap_err();
            assert_eq!((error.row, error.column), (2, 1));
        }
        let multiline = "codigo;descricao\nA;\"linha 1\nlinha 2\"\n";
        let error = parse_csv(multiline, 2, 1).unwrap_err();
        assert_eq!((error.row, error.column), (2, 1));
        assert_eq!(parse_csv(without_newline, 2, 2).unwrap().0.len(), 2);
    }

    #[test]
    fn empty_quoted_final_record_cannot_disappear_without_newline() {
        for ending in ["", "\n", "\r\n"] {
            let input = format!("a;b\r\nx;y\r\n\"\"{ending}");
            let error = parse_csv(&input, 2, 10).unwrap_err();
            assert_eq!((error.row, error.column), (3, 2));
        }
        let (rows, starts) = parse_csv("\"\"", 1, 1).unwrap();
        assert_eq!(rows, vec![vec![String::new()]]);
        assert_eq!(starts, vec![1]);
    }

    #[test]
    fn malformed_trailing_record_rejects_complete_ten_thousand_service_budget() {
        let csv = export_csv(&sample(10_000), NumberLocale::Canonical).unwrap();
        assert!(preview_import(&csv, NumberLocale::Canonical).is_ok());
        let invalid = format!("{}\r\n\"\"", csv.trim_end_matches(['\r', '\n']));
        let error = preview_import(&invalid, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_005, 2));
    }

    #[test]
    fn bare_carriage_return_cannot_hide_a_second_spreadsheet_record() {
        let malicious = "a;b\ncodigo;texto\r=HYPERLINK(1)\n";
        let error = parse_csv(malicious, 2, 10).unwrap_err();
        assert_eq!((error.row, error.column), (2, 2));
        assert!(error.cause.contains("CR isolada"));

        let old_mac_line_ending = "a;b\rc;d";
        assert!(parse_csv(old_mac_line_ending, 2, 10).is_err());

        let legitimate = "a;b\r\ncodigo;\"texto\r\nlegítimo\"\r\n";
        let (rows, starts) = parse_csv(legitimate, 2, 10).unwrap();
        assert_eq!(rows[1][1], "texto\r\nlegítimo");
        assert_eq!(starts, vec![1, 2]);
    }

    #[test]
    fn csv_reports_physical_lines_after_multiline_quoted_fields() {
        let wrong_columns = "a;b\r\n\"nota\nrevisada\";ok\r\nx;y;extra\r\n";
        let error = parse_csv(wrong_columns, 2, 10).unwrap_err();
        assert_eq!((error.row, error.column), (4, 3));

        let formula = "a;b\n\"nota\nrevisada\";ok\nx;=1+1\n";
        let error = parse_csv(formula, 2, 10).unwrap_err();
        assert_eq!((error.row, error.column), (4, 2));

        let unclosed = "a;b\n\"texto\nsem fechamento";
        let error = parse_csv(unclosed, 2, 10).unwrap_err();
        assert_eq!((error.row, error.column), (3, 1));
    }
    #[test]
    fn semantic_error_uses_physical_line_after_multiline_cell() {
        let csv = export_csv(&sample(2), NumberLocale::PtBr).unwrap();
        let mut changed = csv.replacen("Descrição técnica", "\"Descrição\n técnica\"", 1);
        let at = changed.rfind("78,900000").unwrap();
        changed.replace_range(at..at + "78,900000".len(), "preco-invalido");
        let error = preview_import(&changed, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (7, 17));
    }
    #[test]
    fn invalid_schedule_position_reports_real_csv_cell() {
        let mut original = sample(2);
        original.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                90,
                PeriodBasis::Fixed30Days,
                3,
            )
            .unwrap(),
        );
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        let missing_position = csv.replacen("periodo-3;2;", "periodo-3;99;", 1);
        assert_ne!(missing_position, csv);
        let error = preview_import(&missing_position, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (10, 7));
        assert!(error.cause.contains("consecutivas"));

        let duplicate = csv.replacen("periodo-3;2;", "periodo-3;1;", 1);
        assert_ne!(duplicate, csv);
        let error = preview_import(&duplicate, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (10, 7));
        assert!(error.cause.contains("repetida"));
        assert_eq!(preview_import(&csv, NumberLocale::PtBr).unwrap(), original);
    }

    #[test]
    fn schedule_errors_identify_the_real_cell_instead_of_budget_metadata() {
        let mut original = sample(2);
        original.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                90,
                PeriodBasis::Fixed30Days,
                3,
            )
            .unwrap(),
        );
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();

        let zero_deadline = csv.replacen("SCHEDULE;2026-11-01;90;", "SCHEDULE;2026-11-01;0;", 1);
        let error = preview_import(&zero_deadline, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (7, 3));

        let mismatched_deadline =
            csv.replacen("SCHEDULE;2026-11-01;90;", "SCHEDULE;2026-11-01;91;", 1);
        let error = preview_import(&mismatched_deadline, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (7, 3));
        assert!(error.cause.contains("quantidade de períodos"));

        let duplicated = csv.replacen("periodo-3;2;", "periodo-2;2;", 1);
        let error = preview_import(&duplicated, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (10, 6));

        let (mut records, _) = parse_csv(
            csv.strip_prefix(FORMAT_VERSION)
                .unwrap()
                .strip_prefix("\r\n")
                .unwrap(),
            HEADER.len(),
            100,
        )
        .unwrap();
        records
            .iter_mut()
            .rfind(|record| record[0] == "PERIOD")
            .unwrap()[15] = "0".into();
        let mut bad_rateio = format!("{FORMAT_VERSION}\r\n");
        for record in &records {
            csv_row(record, &mut bad_rateio);
        }
        let error = preview_import(&bad_rateio, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (10, 16));
        assert!(error.cause.contains("100%"));

        let no_periods = csv
            .lines()
            .filter(|line| !line.starts_with("PERIOD;"))
            .collect::<Vec<_>>()
            .join("\n");
        let error = preview_import(&no_periods, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (7, 1));

        assert_eq!(preview_import(&csv, NumberLocale::PtBr).unwrap(), original);
    }
    #[test]
    fn last_period_error_after_ten_thousand_services_reports_physical_cell() {
        let mut original = sample(10_000);
        original.schedule = Some(
            BudgetSchedule::linear(
                "2026-11-01".parse().unwrap(),
                90,
                PeriodBasis::Fixed30Days,
                3,
            )
            .unwrap(),
        );
        let csv = export_csv(&original, NumberLocale::PtBr).unwrap();
        let corrupted = csv.replacen("periodo-3;2;", "periodo-2;2;", 1);
        let error = preview_import(&corrupted, NumberLocale::PtBr).unwrap_err();
        assert_eq!((error.row, error.column), (10_008, 6));
        assert_eq!(preview_import(&csv, NumberLocale::PtBr).unwrap(), original);
    }
    #[test]
    fn expensive_service_reports_its_price_cell_not_metadata() {
        let mut original = sample(1);
        let csv = export_csv(&original, NumberLocale::Canonical).unwrap();
        let (mut records, _) = parse_csv(
            csv.strip_prefix(FORMAT_VERSION)
                .unwrap()
                .strip_prefix("\r\n")
                .unwrap(),
            HEADER.len(),
            MAX_RECORDS,
        )
        .unwrap();
        records[3][15] = "99999999999999".into();
        records[3][16] = "99999999999999".into();
        let mut invalid = format!("{FORMAT_VERSION}\r\n");
        for record in &records {
            csv_row(record, &mut invalid);
        }
        let error = preview_import(&invalid, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (5, 17));
        assert!(error.cause.contains("Total do serviço"));

        original.lines[0].quantity = "99999999999999".parse().unwrap();
        original.lines[0].price = "99999999999999".parse().unwrap();
        let error = export_csv(&original, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (5, 17));
        assert!(error.cause.contains("Total do serviço"));
    }
    #[test]
    fn control_chars_and_quoted_carriage_returns_reject_whole_batch() {
        let original = sample(10_000);
        let valid = export_csv(&original, NumberLocale::Canonical).unwrap();
        let mut invalid = valid.clone();
        let target = "Descrição técnica";
        let pos = invalid.rfind(target).unwrap();
        invalid.replace_range(pos..pos + target.len(), "Descrição\u{001b}[31m");
        let error = preview_import(&invalid, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 14));
        assert!(error.cause.contains("Conteúdo executável"));

        let mut quoted = valid;
        let pos = quoted.rfind(target).unwrap();
        quoted.replace_range(pos..pos + target.len(), "\"Nota\rmaliciosa\"");
        let error = preview_import(&quoted, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (10_004, 14));
        assert!(error.cause.contains("CR isolada"));
    }
    #[test]
    fn export_rejects_controls_in_single_line_budget_fields() {
        let mut original = sample(1);
        original.lines[0].description = "Nota\rmaliciosa".into();
        let error = export_csv(&original, NumberLocale::Canonical).unwrap_err();
        assert_eq!((error.row, error.column), (5, 14));
        assert!(error.cause.contains("CR isolada"));

        let valid = sample(1);
        let csv = export_csv(&valid, NumberLocale::Canonical).unwrap();
        for description in ["Nota\r\nlegítima", "Nota\nlegítima", "Nota\tlegítima"] {
            original.lines[0].description = description.into();
            assert!(original.validate().is_err());
            let error = export_csv(&original, NumberLocale::Canonical).unwrap_err();
            assert_eq!((error.row, error.column), (5, 14));
            assert!(error.cause.contains("caracteres de controle"));

            let invalid = csv.replacen("Descrição técnica", &format!("\"{description}\""), 1);
            let error = preview_import(&invalid, NumberLocale::Canonical).unwrap_err();
            assert_eq!((error.row, error.column), (5, 14));
        }
        assert_eq!(
            preview_import(&csv, NumberLocale::Canonical).unwrap(),
            valid
        );
    }
    #[test]
    fn quote_and_delimiter_are_not_executable() {
        let mut original = sample(1);
        original.lines[0].description = "Materiais; \"revisados\"".into();
        let csv = export_csv(&original, NumberLocale::Canonical).unwrap();
        assert_eq!(
            preview_import(&csv, NumberLocale::Canonical).unwrap(),
            original
        );
    }
}
