//! Importação e exportação da planilha orçamentária em CSV e XLSX (issue 19; decisão
//! 0017; ORC27 e UX07).
//!
//! - o arquivo vai para a fila; a leitura roda no serviço de tarefas, sem avaliar
//!   fórmula, macro ou vínculo externo, e guarda só as células como texto;
//! - a prévia é calculada como a pessoa que enviou, contra a versão atual da revisão:
//!   inclusões, alterações, linhas sem mudança, rejeições com célula e motivo, e o total
//!   antes e depois;
//! - uma linha rejeitada impede a importação inteira até a correção do arquivo ou a
//!   exclusão explícita da linha; importar aplica o lote todo numa única operação, com a
//!   reserva de edição, a versão vista e o resumo da prévia;
//! - a exportação leva formato, revisão, versão, filtro, número de serviços, total e data
//!   de emissão, e reimportada não muda nada.
use super::*;
use crate::auth::organizations::budget_sheet_format::{
    self as format, Action, Analysis, ExportValue, FORMAT, Field, FileProblem, Level, Mapping,
    Meta, Target, TargetItem, TargetNode,
};
use base64::Engine as _;
use canteiro_contracts::catalogs::NumericConvention;
use canteiro_persistence::budget_sheets::*;
use canteiro_spreadsheet::{self as sheetio, Cell, Kind, Limits, ReadError, Row};
use sha2::{Digest, Sha256};

/// Arquivo de até 10 MiB.
pub(crate) const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
/// Linhas de dados: serviços e níveis no limite da revisão, com folga para linhas em
/// branco e de metadados.
const MAX_ROWS: u32 = 13_000;
/// Linhas mostradas na prévia.
const PREVIEW_LINES: usize = 800;
const IMPORT_LEASE_SECONDS: i32 = 120;
/// Tentativas de leitura interrompidas antes de recusar o arquivo.
const MAX_ATTEMPTS: i32 = 3;

/// Texto decodificado de todas as células do XLSX, contadas as repetições de uma
/// string compartilhada.
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

fn limits() -> Limits {
    Limits {
        max_bytes: MAX_FILE_BYTES,
        max_rows: MAX_ROWS + 50,
        max_shared_strings: (MAX_ROWS as usize + 50) * 40,
        max_text_bytes: MAX_TEXT_BYTES,
        ..Limits::default()
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(bytes))
}

fn import_unavailable() -> AuthError {
    conflict(
        "import_unavailable",
        "Este lote de importação não está disponível para você: ele é de outra pessoa, de outra revisão ou já foi decidido. Abra a revisão de novo para ver os lotes atuais. Nada foi gravado.",
    )
}

fn convention(text: &str) -> Result<NumericConvention, AuthError> {
    NumericConvention::parse(text).ok_or_else(|| {
        input("Escolha a convenção numérica: brasileira (1.234,56) ou com ponto decimal (1234.56).")
    })
}

fn status_label(status: &str) -> &'static str {
    match status {
        "queued" => "Na fila de leitura",
        "ready" => "Prévia pronta",
        "failed" => "Arquivo recusado",
        "applied" => "Importado",
        "discarded" => "Descartado",
        _ => "",
    }
}

fn read_problem(error: ReadError) -> (&'static str, String) {
    let text = match error {
        ReadError::Unsupported => "O arquivo não é CSV nem XLSX. Salve a planilha como XLSX (Pasta de Trabalho do Excel) ou CSV UTF-8 e envie de novo.".to_owned(),
        ReadError::Macro => "O arquivo tem macro ou conteúdo executável e não foi aberto. Salve como XLSX sem macros (não XLSM) e envie de novo.".to_owned(),
        ReadError::Encrypted => "O arquivo está protegido por senha e não foi aberto. Remova a senha, salve e envie de novo.".to_owned(),
        ReadError::TooLarge => "O arquivo passa do tamanho aceito: até 10 MiB enviados e, no XLSX, até 128 MiB descompactados e 16 MiB de texto nas células, contando cada repetição de um texto. Divida a planilha ou remova abas, imagens e textos repetidos que não fazem parte do orçamento.".to_owned(),
        ReadError::TooManyRows => format!("O arquivo tem mais de {} linhas. Divida a importação em partes.", thousands(MAX_ROWS)),
        ReadError::TooManyColumns => "O arquivo tem mais de 40 colunas. Deixe só as colunas do orçamento e envie de novo.".to_owned(),
        ReadError::CellTooLong { row } if row > 0 => format!("A linha {row} tem uma célula com mais de 2.000 caracteres. Encurte o texto e envie de novo."),
        ReadError::CellTooLong { .. } => "O arquivo tem uma célula com mais de 2.000 caracteres. Encurte o texto e envie de novo.".to_owned(),
        ReadError::Malformed => "O arquivo está danificado ou fora do padrão e não foi lido. Abra no programa de planilhas, salve de novo como XLSX ou CSV UTF-8 e envie.".to_owned(),
        ReadError::Encoding { row } => format!("A linha {row} não está em UTF-8. Salve como CSV UTF-8 e envie de novo."),
        ReadError::Empty => "O arquivo está vazio.".to_owned(),
    };
    (error.code(), text)
}

fn thousands(value: u32) -> String {
    format_decimal_pt_br(&value.to_string())
}

// Células guardadas como JSON: texto sempre, nunca número de ponto flutuante.

fn cell_json(cell: &Cell) -> Value {
    match cell {
        Cell::Empty => Value::Null,
        Cell::Text(t) => json!({"s": t}),
        Cell::Number(n) => json!({"n": n}),
        Cell::Bool(b) => json!({"b": b}),
        Cell::Error(e) => json!({"e": e}),
        Cell::Formula { cached, external } => json!({
            "f": cached.as_ref().map(|c| cell_json(c)).unwrap_or(Value::Null),
            "x": external,
        }),
    }
}

fn json_cell(value: &Value) -> Cell {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    if let Some(t) = text("s") {
        Cell::Text(t)
    } else if let Some(n) = text("n") {
        Cell::Number(n)
    } else if let Some(b) = value.get("b").and_then(Value::as_bool) {
        Cell::Bool(b)
    } else if let Some(e) = text("e") {
        Cell::Error(e)
    } else if let Some(f) = value.get("f") {
        let cached = json_cell(f);
        Cell::Formula {
            cached: (!matches!(cached, Cell::Empty)).then(|| Box::new(cached)),
            external: value.get("x").and_then(Value::as_bool).unwrap_or(true),
        }
    } else {
        Cell::Empty
    }
}

/// Resultado da leitura do arquivo.
pub(crate) struct Parsed {
    pub sheet: String,
    pub header_line: u32,
    pub titles: Vec<String>,
    pub mapping: Mapping,
    pub rows: Vec<Row>,
    pub notes: sheetio::SheetNotes,
}

fn csv_delimiter(bytes: &[u8]) -> u8 {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(64 * 1024)]);
    let line = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}'))
        .find(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .unwrap_or("");
    let count = |d: char| {
        let mut quoted = false;
        line.chars()
            .filter(|c| {
                if *c == '"' {
                    quoted = !quoted;
                }
                !quoted && *c == d
            })
            .count()
    };
    [(b';', count(';')), (b'\t', count('\t')), (b',', count(','))]
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .filter(|(_, n)| *n > 0)
        .map_or(b';', |(d, _)| d)
}

/// Lê o arquivo sem avaliar nada e encontra o cabeçalho. Função pura, usada pela fila.
pub(crate) fn read_file(kind: &str, bytes: &[u8]) -> Result<Parsed, (&'static str, String)> {
    let limits = limits();
    let (sheet, rows, notes) = match kind {
        "xlsx" => {
            let book =
                sheetio::read_xlsx(bytes, format::DATA_SHEET, &limits).map_err(read_problem)?;
            (book.sheet, book.rows, book.notes)
        }
        "csv" => (
            String::new(),
            sheetio::read_csv(bytes, csv_delimiter(bytes), &limits).map_err(read_problem)?,
            sheetio::SheetNotes::default(),
        ),
        _ => return Err(read_problem(ReadError::Unsupported)),
    };
    let (index, mapping, titles) = match format::find_header(&rows) {
        Some(found) => found,
        None => {
            // Sem cabeçalho reconhecido: a primeira linha preenchida vira cabeçalho e a
            // pessoa escolhe as colunas.
            let index = rows
                .iter()
                .position(|r| !format::is_meta(r) && !r.cells.iter().all(Cell::is_empty))
                .ok_or(("empty", "O arquivo não tem linhas preenchidas.".to_owned()))?;
            let titles = rows[index].cells.iter().map(format::plain).collect();
            (index, Mapping::new(), titles)
        }
    };
    let header_line = rows[index].number;
    // Depois do cabeçalho, toda linha preenchida é dado, mesmo começando com `#`.
    let data: Vec<Row> = rows
        .into_iter()
        .skip(index + 1)
        .filter(|r| !r.cells.iter().all(Cell::is_empty))
        .collect();
    if data.is_empty() {
        return Err((
            "empty",
            "O arquivo não tem linhas de dados abaixo do cabeçalho.".to_owned(),
        ));
    }
    if data.len() as u32 > MAX_ROWS {
        return Err(read_problem(ReadError::TooManyRows));
    }
    Ok(Parsed {
        sheet,
        header_line: header_line.min(100),
        titles: titles
            .into_iter()
            .map(|t: String| t.chars().take(80).collect())
            .collect(),
        mapping,
        rows: data,
        notes,
    })
}

/// Notas da leitura guardadas com o lote, em JSON.
fn notes_json(notes: &sheetio::SheetNotes) -> String {
    json!({
        "linhas_ocultas": notes.hidden_rows,
        "total_linhas_ocultas": notes.hidden_row_count,
        "colunas_ocultas": notes.hidden_columns,
        "formatos": notes
            .odd_formats
            .iter()
            .map(|(c, (first, count))| json!([c, first, count]))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

/// Avisos da prévia a partir das notas da leitura, só para o que importa ao orçamento:
/// linhas ocultas, colunas ocultas mapeadas e formatos nas colunas numéricas mapeadas.
fn file_notes(stored: Option<&str>, mapping: &Mapping) -> Vec<String> {
    let Some(v) = stored.and_then(|t| serde_json::from_str::<Value>(t).ok()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let hidden: Vec<String> = v["linhas_ocultas"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|n| n.to_string())
                .collect()
        })
        .unwrap_or_default();
    let count = v["total_linhas_ocultas"].as_u64().unwrap_or(0);
    if count > 0 {
        let more = count.saturating_sub(hidden.len() as u64);
        out.push(format!(
            "O arquivo tem {count} {} na planilha ({}{}). {} na importação como as outras: confira antes de importar.",
            if count == 1 { "linha oculta" } else { "linhas ocultas" },
            hidden.join(", "),
            if more > 0 { format!(" e mais {more}") } else { String::new() },
            if count == 1 { "Ela entra" } else { "Elas entram" }
        ));
    }
    let by_column: BTreeMap<usize, Field> = mapping.iter().map(|(f, c)| (*c, *f)).collect();
    let columns: Vec<String> = v["colunas_ocultas"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .filter_map(|c| by_column.get(&(c as usize)).map(|f| (c, f)))
                .map(|(c, f)| format!("{} ({})", sheetio::column_name(c as usize), f.header()))
                .collect()
        })
        .unwrap_or_default();
    if !columns.is_empty() {
        out.push(format!(
            "Colunas usadas na importação estão ocultas na planilha: {}. Confira os valores dessas colunas na prévia.",
            columns.join(", ")
        ));
    }
    for entry in v["formatos"].as_array().into_iter().flatten() {
        let (Some(c), Some(first), Some(n)) =
            (entry[0].as_u64(), entry[1].as_u64(), entry[2].as_u64())
        else {
            continue;
        };
        if let Some(f) = by_column.get(&(c as usize))
            && matches!(f, Field::Quantity | Field::UnitPrice | Field::Total)
        {
            out.push(format!(
                "A coluna {} ({}) tem {n} {} com formato que pode mostrar na planilha um valor diferente do guardado (a primeira na linha {first}). A importação usa o valor guardado, que aparece nesta prévia.",
                sheetio::column_name(c as usize),
                f.header(),
                if n == 1 { "célula" } else { "células" }
            ));
        }
    }
    out
}

fn mapping_json(mapping: &Mapping) -> String {
    let map: BTreeMap<&str, usize> = mapping.iter().map(|(f, c)| (f.key(), *c)).collect();
    serde_json::to_string(&map).unwrap_or_else(|_| "{}".into())
}

/// Mapeamento legível para o histórico: campo e coluna da planilha.
fn mapping_text(mapping: &Mapping) -> String {
    mapping
        .iter()
        .map(|(f, c)| format!("{}: coluna {}", f.header(), sheetio::column_name(*c)))
        .collect::<Vec<_>>()
        .join("; ")
}

fn mapping_of(text: Option<&str>) -> Mapping {
    let map: BTreeMap<String, usize> = text
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    map.into_iter()
        .filter_map(|(k, c)| Field::parse(&k).map(|f| (f, c)))
        .collect()
}

/// Leitura dos lotes na fila (serviço de tarefas).
#[derive(Clone)]
pub struct BudgetSheetWorker {
    jobs: BudgetSheetJobs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetReadSummary {
    pub ready: u32,
    pub failed: u32,
    pub skipped: u32,
    /// Lotes encerrados ou com o nome apagado pelo prazo de guarda.
    pub expired: u32,
    /// A manutenção dos prazos falhou nesta volta (revisão 020, N2): a leitura da fila
    /// segue e a manutenção é tentada de novo na volta seguinte.
    pub expire_failed: bool,
}

impl BudgetSheetWorker {
    pub fn new(jobs: BudgetSheetJobs) -> Self {
        Self { jobs }
    }

    pub async fn run_once(&self, batch: i32) -> Result<SheetReadSummary, AuthError> {
        // Prazos de guarda (decisão 0017, P20): lotes abertos há mais de 30 dias são
        // encerrados e nomes de arquivo antigos, apagados.
        // Uma falha nessa manutenção (bloqueio, tempo esgotado) não para a leitura dos
        // lotes na fila (revisão 020, N2).
        let mut summary = SheetReadSummary::default();
        match self.jobs.expire(200).await {
            Ok(n) => summary.expired = n.max(0) as u32,
            Err(_) => {
                summary.expire_failed = true;
                tracing::warn!(
                    "a manutenção dos prazos de guarda dos lotes de importação falhou; a fila segue e a manutenção é tentada de novo na próxima volta"
                );
            }
        }
        for queued in self.jobs.ready(batch).await? {
            let lease = Uuid::new_v4();
            let Some(claimed) = self.jobs.claim(queued, lease, IMPORT_LEASE_SECONDS).await? else {
                summary.skipped += 1;
                continue;
            };
            if claimed.attempts > MAX_ATTEMPTS {
                self.jobs
                    .finish_failed(queued, lease, "unreadable", "A leitura do arquivo foi interrompida várias vezes. Abra no programa de planilhas, salve de novo e envie outra vez.")
                    .await?;
                summary.failed += 1;
                continue;
            }
            let kind = claimed.file_kind.clone();
            // Leitura fora do executor assíncrono; uma falha inesperada recusa só este lote.
            let parsed =
                tokio::task::spawn_blocking(move || read_file(&kind, &claimed.content)).await;
            let failure = match parsed {
                Ok(Ok(p)) => {
                    let titles = serde_json::to_string(&p.titles).unwrap_or_else(|_| "[]".into());
                    let rows: Vec<(i32, String)> = p
                        .rows
                        .iter()
                        .map(|r| {
                            let cells: Vec<Value> = r.cells.iter().map(cell_json).collect();
                            (r.number as i32, Value::Array(cells).to_string())
                        })
                        .collect();
                    let written = self
                        .jobs
                        .finish_ready(
                            queued,
                            lease,
                            &ReadSheet {
                                sheet: &p.sheet,
                                header_line: p.header_line as i32,
                                titles: &titles,
                                mapping: &mapping_json(&p.mapping),
                                notes: &notes_json(&p.notes),
                                rows: &rows,
                            },
                        )
                        .await?;
                    match written {
                        Saved::Done => {
                            summary.ready += 1;
                            continue;
                        }
                        // O banco recusou o que foi lido (valor fora das restrições): o
                        // defeito é do arquivo, e o lote é recusado sem nova tentativa.
                        Saved::Refused | Saved::Duplicate => read_problem(ReadError::Malformed),
                        Saved::Stale => {
                            summary.skipped += 1;
                            continue;
                        }
                    }
                }
                Ok(Err(problem)) => problem,
                Err(_) => (
                    "unreadable",
                    "O arquivo não pôde ser lido. Abra no programa de planilhas, salve de novo como XLSX ou CSV UTF-8 e envie.".to_owned(),
                ),
            };
            if self
                .jobs
                .finish_failed(queued, lease, failure.0, &failure.1)
                .await?
            {
                summary.failed += 1;
            } else {
                summary.skipped += 1;
            }
        }
        Ok(summary)
    }
}

/// Revisão de destino no formato da análise.
async fn target_of(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    sheet: &Sheet,
) -> Result<Target, AuthError> {
    let numbers = sheet.numbers()?;
    let groups = tx.budget_service_groups(tenant).await?;
    let codes: BTreeMap<Uuid, String> = groups.iter().map(|g| (g.id, g.code.clone())).collect();
    Ok(Target {
        nodes: sheet
            .nodes
            .iter()
            .map(|n| TargetNode {
                id: n.id,
                kind: NodeKind::parse(&n.kind).unwrap_or(NodeKind::Group),
                parent: n.parent_id,
                title: n.title.clone(),
                group_code: n.service_group_id.and_then(|g| codes.get(&g).cloned()),
                number: numbers.get(&n.id.to_string()).cloned().unwrap_or_default(),
            })
            .collect(),
        items: sheet
            .items
            .iter()
            .map(|i| TargetItem {
                id: i.id,
                node: i.node_id,
                code: i.code.clone(),
                description: i.description.clone(),
                unit: i.unit.clone(),
                quantity: dec(&i.quantity),
                unit_price: dec(&i.unit_price),
                total: dec(&i.line_total),
                origin: origin_text(i),
                number: numbers.get(&i.id.to_string()).cloned().unwrap_or_default(),
            })
            .collect(),
        groups: groups
            .into_iter()
            .map(|g| (g.code, (g.id, g.active)))
            .collect(),
    })
}

/// Prévia calculada: análise, linhas excluídas e resumo criptográfico.
struct Computed {
    analysis: Option<Analysis>,
    problem: Option<String>,
    excluded: BTreeSet<u32>,
    /// Linhas excluídas como estão no arquivo: número, item, nível e conteúdo.
    excluded_rows: Vec<(u32, String, String, String)>,
    rows: usize,
    mapping: Mapping,
    convention: NumericConvention,
    missing: Vec<Field>,
    total_after: ExactDecimal,
    hash: String,
}

fn rows_of(stored: &[StoredSheetRow], skip_excluded: bool) -> Vec<Row> {
    stored
        .iter()
        .filter(|r| !(skip_excluded && r.excluded))
        .map(|r| Row {
            number: r.line.max(0) as u32,
            cells: serde_json::from_str::<Vec<Value>>(&r.cells)
                .unwrap_or_default()
                .iter()
                .map(json_cell)
                .collect(),
        })
        .collect()
}

async fn compute(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    import: &StoredSheetImport,
    sheet: &Sheet,
) -> Result<Computed, AuthError> {
    let stored = tx.sheet_import_rows(tenant, import.id).await?;
    let excluded: BTreeSet<u32> = stored
        .iter()
        .filter(|r| r.excluded)
        .map(|r| r.line.max(0) as u32)
        .collect();
    let mapping = mapping_of(import.mapping.as_deref());
    let convention =
        NumericConvention::parse(&import.convention).unwrap_or(NumericConvention::PtBr);
    let missing = format::missing(&mapping);
    let excluded_rows = rows_of(&stored, false)
        .into_iter()
        .filter(|row| excluded.contains(&row.number))
        .take(PREVIEW_LINES)
        .map(|row| {
            let cell = |f: Field| {
                mapping
                    .get(&f)
                    .and_then(|i| row.cells.get(*i))
                    .map(format::plain)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            let text = [cell(Field::Code), cell(Field::Description)]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (row.number, cell(Field::Item), cell(Field::Level), text)
        })
        .collect();
    let target = target_of(tx, tenant, sheet).await?;
    let before = target.total().map_err(|_| rule(BudgetError::Overflow))?;
    let mut rows = vec![Row {
        number: import.header_line.unwrap_or(1).max(0) as u32,
        cells: vec![],
    }];
    rows.extend(rows_of(&stored, true));
    let (analysis, problem) = if !missing.is_empty() {
        (None, None)
    } else {
        match format::analyze_file(
            &rows,
            0,
            &mapping,
            convention,
            import.file_kind == "xlsx",
            &target,
        ) {
            Ok(a) => (Some(a), None),
            Err(FileProblem::NoRows) => (
                None,
                Some("Todas as linhas foram excluídas da importação. Devolva linhas ou descarte o lote.".to_owned()),
            ),
            Err(FileProblem::TooMany) => (
                None,
                Some(format!(
                    "A revisão passaria de {} serviços ou {} níveis. Divida o orçamento ou importe em outra revisão.",
                    thousands(rules::MAX_ITEMS as u32),
                    thousands(rules::MAX_NODES as u32)
                )),
            ),
        }
    };
    let mut total_after = before;
    if let Some(a) = &analysis {
        for l in a.lines.iter().filter(|l| l.action != Action::Rejected) {
            total_after = total_after
                .checked_add(dec(&l.payload.delta))
                .map_err(|_| rule(BudgetError::Overflow))?;
        }
    }
    let lines: Vec<Value> = analysis
        .as_ref()
        .map(|a| {
            a.lines
                .iter()
                .map(|l| json!([l.line, l.action.as_str(), l.payload]))
                .collect()
        })
        .unwrap_or_default();
    let hash = sha256_hex(
        json!({
            "lote": import.id,
            "versao": r.version,
            "mapeamento": mapping_json(&mapping),
            "convencao": convention.as_str(),
            "excluidas": excluded,
            "linhas": lines,
        })
        .to_string()
        .as_bytes(),
    );
    Ok(Computed {
        analysis,
        problem,
        excluded,
        excluded_rows,
        rows: stored.len(),
        mapping,
        convention,
        missing,
        total_after,
        hash,
    })
}

fn level_label(level: Option<Level>) -> String {
    level.map(Level::label).unwrap_or("").to_owned()
}

fn action_label(action: Action) -> &'static str {
    match action {
        Action::Insert => "Inclui",
        Action::Update => "Altera",
        Action::Unchanged => "Sem mudança",
        Action::Rejected => "Rejeitada",
    }
}

fn counts(a: &Analysis) -> (u32, u32, u32, u32, u32) {
    let count = |action| a.lines.iter().filter(|l| l.action == action).count() as u32;
    let warnings = a.lines.iter().filter(|l| !l.warnings.is_empty()).count() as u32;
    (
        count(Action::Insert),
        count(Action::Update),
        count(Action::Unchanged),
        count(Action::Rejected),
        warnings,
    )
}

fn preview_view(
    import: &StoredSheetImport,
    c: Option<&Computed>,
    r: &StoredBudgetRevision,
    before: ExactDecimal,
    editing: bool,
) -> ImportPreview {
    let titles: Vec<String> = import
        .titles
        .as_deref()
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    let mut view = ImportPreview {
        id: import.id.to_string(),
        file_name: import.file_name.clone(),
        file_kind: import.file_kind.to_uppercase(),
        file_sha256: import.file_sha256.clone(),
        status: import.status.clone(),
        status_label: status_label(&import.status).into(),
        sheet: import.sheet_name.clone().unwrap_or_default(),
        numeric_convention: import.convention.clone(),
        columns: titles
            .iter()
            .enumerate()
            .map(|(i, t)| OptionView {
                id: i.to_string(),
                label: if t.trim().is_empty() {
                    format!("Coluna {}", sheetio::column_name(i))
                } else {
                    format!("{}: {t}", sheetio::column_name(i))
                },
            })
            .collect(),
        total_before: money(before),
        total_after: money(before),
        version: r.version,
        ..ImportPreview::default()
    };
    match import.status.as_str() {
        "queued" => {
            view.message = "O arquivo está na fila de leitura. Você pode sair desta tela; a prévia fica aqui quando a leitura terminar.".into();
        }
        "failed" => {
            view.message = format!(
                "{} Nada foi importado.",
                import.failure_message.clone().unwrap_or_default()
            );
        }
        "discarded" => view.message = "Lote descartado. Nada foi importado.".into(),
        // Montada por `applied_message`, a partir do registro de auditoria.
        "applied" => {}
        _ => {}
    }
    let Some(c) = c else {
        return view;
    };
    view.numeric_convention = c.convention.as_str().into();
    view.fields = Field::ALL
        .iter()
        .map(|f| MappingView {
            field: f.key().into(),
            label: f.header().into(),
            required: format::REQUIRED.contains(f) || format::SERVICE_REQUIRED.contains(f),
            column: c.mapping.get(f).map(|c| *c as u32),
        })
        .collect();
    view.missing = c.missing.iter().map(|f| f.header().to_owned()).collect();
    view.rows = c.rows as u32;
    view.excluded = c.excluded.len() as u32;
    view.preview_hash = c.hash.clone();
    view.total_after = money(c.total_after);
    if !c.missing.is_empty() {
        view.blocked_reason = format!(
            "Escolha a coluna de {} para ver a prévia.",
            view.missing.join(", ")
        );
    } else if let Some(problem) = &c.problem {
        view.blocked_reason = problem.clone();
    }
    if let Some(a) = &c.analysis {
        let (inserts, updates, unchanged, rejected, warnings) = counts(a);
        view.inserts = inserts;
        view.updates = updates;
        view.unchanged = unchanged;
        view.rejected = rejected;
        view.warnings = warnings;
        view.valid = inserts + updates + unchanged;
        view.absent = a.absent as u32;
        let order = |l: &format::Line| match l.action {
            Action::Rejected => 0,
            Action::Update => 1,
            Action::Insert => 2,
            Action::Unchanged if !l.warnings.is_empty() => 3,
            Action::Unchanged => 4,
        };
        let mut sorted: Vec<&format::Line> = a.lines.iter().collect();
        sorted.sort_by_key(|l| (order(l), l.line));
        for l in sorted.iter().take(PREVIEW_LINES) {
            view.lines.push(ImportLine {
                line: l.line,
                item: l.item.clone(),
                level: level_label(l.payload.level),
                action: l.action.as_str().into(),
                action_label: action_label(l.action).into(),
                text: if l.payload.code.is_empty() {
                    l.payload.text.clone()
                } else {
                    format!("{} {}", l.payload.code, l.payload.text)
                },
                issues: l
                    .issues
                    .iter()
                    .map(|n| format!("{} ({}): {}", n.cell, n.column, n.message))
                    .collect(),
                warnings: l
                    .warnings
                    .iter()
                    .map(|n| format!("{} ({}): {}", n.cell, n.column, n.message))
                    .collect(),
                changes: l
                    .changes
                    .iter()
                    .map(|ch| format!("{}: {} → {}", ch.field, ch.before, ch.after))
                    .collect(),
            });
        }
        view.lines_omitted = a.lines.len().saturating_sub(PREVIEW_LINES) as u32;
        view.excluded_omitted = c.excluded.len().saturating_sub(c.excluded_rows.len()) as u32;
        view.file_notes = file_notes(import.sheet_notes.as_deref(), &c.mapping);
        for (line, item, level, text) in &c.excluded_rows {
            view.lines.push(ImportLine {
                line: *line,
                item: item.clone(),
                level: level.clone(),
                text: text.clone(),
                action: "excluded".into(),
                action_label: "Excluída da importação".into(),
                ..ImportLine::default()
            });
        }
        view.effect = if rejected > 0 {
            format!(
                "Nada será importado: {} {} rejeitada{}. Corrija o arquivo e envie de novo, ou exclua as linhas rejeitadas desta importação.",
                rejected,
                if rejected == 1 {
                    "linha está"
                } else {
                    "linhas estão"
                },
                if rejected == 1 { "" } else { "s" }
            )
        } else if inserts + updates == 0 {
            "Nada a importar: todas as linhas já estão iguais na revisão.".into()
        } else {
            format!(
                "Ao importar, de uma vez: {inserts} {} e {updates} {}; {unchanged} sem mudança. {} Nada é excluído. Total da revisão: {} para {}.",
                if inserts == 1 {
                    "linha incluída"
                } else {
                    "linhas incluídas"
                },
                if updates == 1 {
                    "alterada"
                } else {
                    "alteradas"
                },
                match a.absent {
                    0 => "Todas as linhas da revisão estão no arquivo.".to_owned(),
                    1 => "1 linha da revisão não está no arquivo e continua como está.".to_owned(),
                    n => format!(
                        "{n} linhas da revisão não estão no arquivo e continuam como estão."
                    ),
                },
                money(before),
                money(c.total_after),
            )
        };
        if view.blocked_reason.is_empty() {
            view.blocked_reason = if rejected > 0 || inserts + updates == 0 {
                view.effect.clone()
            } else if !editing {
                "Clique em Editar planilha para reservar a edição antes de importar.".into()
            } else {
                String::new()
            };
        }
        view.can_confirm = import.status == "ready" && view.blocked_reason.is_empty();
    }
    view
}

/// Lotes e prévia para a tela da revisão.
pub(super) async fn revision_imports(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    sheet: &Sheet,
    query: &BudgetQuery,
    editing: bool,
) -> Result<(Vec<ImportSummary>, Option<ImportPreview>), AuthError> {
    let list = tx.sheet_imports_of(tenant, r.id, actor.id, 10).await?;
    let summaries = list
        .iter()
        .map(|i| ImportSummary {
            id: i.id.to_string(),
            file_name: i.file_name.clone(),
            status: i.status.clone(),
            status_label: status_label(&i.status).into(),
            created_at: local_time(i.created_at),
        })
        .collect();
    let chosen = match &query.import {
        Some(id) => list.iter().find(|i| i.id.to_string() == *id),
        None => list
            .iter()
            .find(|i| matches!(i.status.as_str(), "queued" | "ready")),
    };
    let Some(import) = chosen else {
        return Ok((summaries, None));
    };
    let before = sheet.totals()?.revision_total;
    let computed = if import.status == "ready" {
        Some(compute(tx, tenant, r, import, sheet).await?)
    } else {
        None
    };
    let mut view = preview_view(import, computed.as_ref(), r, before, editing);
    // Revisão 020, N4: o resumo do lote importado vem do registro de auditoria da
    // importação (encadeado e só de inclusão), não do resumo gravado no lote.
    if import.status == "applied" {
        view.message = applied_message(tx, tenant, r, import).await?;
    }
    Ok((summaries, Some(view)))
}

/// Resumo do lote importado lido do registro de auditoria da importação, na versão que
/// ela produziu (revisão 020, N4). Sem o registro, a tela diz que o resumo não está
/// disponível em vez de mostrar números do lote.
async fn applied_message(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    import: &StoredSheetImport,
) -> Result<String, AuthError> {
    let when = import.decided_at.map(local_time).unwrap_or_default();
    let version = import.applied_version.unwrap_or_default();
    let record = match import.applied_version {
        Some(v) => {
            tx.audit_at_version(tenant, "budget_sheet_imported", r.id, v)
                .await?
        }
        None => None,
    };
    let Some(record) = record else {
        return Ok(format!(
            "Importado em {when} na versão {version} da revisão. O resumo da importação não está disponível; confira o histórico do orçamento."
        ));
    };
    let parse = |t: Option<&str>| -> Value {
        t.and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or(Value::Null)
    };
    let (before, after) = (
        parse(record.before.as_deref()),
        parse(record.after.as_deref()),
    );
    let money_of = |v: &Value| v.as_str().map(format_decimal_pt_br).unwrap_or_default();
    Ok(format!(
        "Importado em {when} na versão {version} da revisão: {} serviços incluídos, {} alterados e {} níveis incluídos ou renomeados. Total de R$ {} para R$ {}.",
        after["servicos_incluidos"].as_u64().unwrap_or(0),
        after["servicos_alterados"].as_u64().unwrap_or(0),
        after["niveis"].as_u64().unwrap_or(0),
        money_of(&before["total"]),
        money_of(&after["total"]),
    ))
}

/// Dados do que a exportação leva, para a tela.
pub(super) fn export_view(sheet: &Sheet) -> Result<ExportView, AuthError> {
    Ok(ExportView {
        services: sheet.items.len() as u32,
        levels: sheet.nodes.len() as u32,
        total: money(sheet.totals()?.revision_total),
        filter: "Todos os níveis e serviços ativos da revisão".into(),
        format: FORMAT.into(),
    })
}

/// Lote da própria pessoa na revisão do comando.
async fn own_import(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    id: &str,
) -> Result<StoredSheetImport, AuthError> {
    let id = Uuid::parse_str(id.trim()).map_err(|_| import_unavailable())?;
    tx.sheet_import(tenant, id, true)
        .await?
        .filter(|i| i.created_by == actor.id && i.revision_id == r.id)
        .ok_or_else(import_unavailable)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) async fn apply_import(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    lease_id: &str,
    expected_version: i64,
    step: &ImportStep,
) -> Result<(String, Option<Uuid>), AuthError> {
    let tenant = reach.tenant;
    let audit = |action: &'static str, subject: Uuid| {
        AuditDraft::new(action, "budget_sheet_import", Some(subject))
            .scope(Some(b.id))
            .after("revisao", r.sequence)
            .after("formato", FORMAT)
    };
    if !matches!(step, ImportStep::Discard { .. }) {
        require_lease(tx, actor, tenant, r.id, lease_id).await?;
    }
    match step {
        ImportStep::Upload {
            file_name,
            numeric_convention,
            content_base64,
        } => {
            let name = text(file_name, 1, 200, "o nome do arquivo")?;
            let conv = convention(numeric_convention)?;
            if content_base64.len() > MAX_FILE_BYTES / 3 * 4 + 8 {
                return Err(input("O arquivo passa de 10 MiB. Divida a planilha."));
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(content_base64.trim())
                .map_err(|_| {
                    input("O arquivo não chegou inteiro. Escolha o arquivo de novo e envie.")
                })?;
            if bytes.len() > MAX_FILE_BYTES {
                return Err(input("O arquivo passa de 10 MiB. Divida a planilha."));
            }
            let kind = match sheetio::detect(&name, &bytes) {
                Ok(Kind::Xlsx) => "xlsx",
                Ok(Kind::Csv) => "csv",
                Err(e) => return Err(input(read_problem(e).1)),
            };
            let sha = sha256_hex(&bytes);
            let open = tx.sheet_import_open(tenant, r.id, actor.id, &sha).await?;
            // Teste da corrida (revisão 020, N3): finge que o outro envio ainda não gravou.
            #[cfg(test)]
            let open = open.filter(|_| !races::open_check_skipped(r.id));
            if let Some(open) = open {
                return Ok((
                    "Este mesmo arquivo já está em um lote aberto desta revisão. Abrimos a mesma prévia; nada foi duplicado.".into(),
                    Some(open.id),
                ));
            }
            let id = Uuid::new_v4();
            // Envio duplo do mesmo arquivo (outra chave): a segunda transação esbarra no
            // lote aberto da primeira e abre o mesmo lote (P15), sem erro de código.
            tx.savepoint().await?;
            let inserted = tx
                .sheet_import_insert(
                    tenant,
                    &NewSheetImport {
                        id,
                        budget_id: b.id,
                        revision_id: r.id,
                        file_name: &name,
                        file_kind: kind,
                        file_sha256: &sha,
                        content: &bytes,
                        convention: conv.as_str(),
                    },
                    actor.id,
                )
                .await?;
            if inserted == Saved::Duplicate {
                tx.rollback_to_savepoint().await?;
                if let Some(open) = tx.sheet_import_open(tenant, r.id, actor.id, &sha).await? {
                    return Ok((
                        "Este mesmo arquivo já está em um lote aberto desta revisão. Abrimos a mesma prévia; nada foi duplicado.".into(),
                        Some(open.id),
                    ));
                }
                return Err(refused());
            }
            done(inserted)?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_sheet_import_queued", id)
                    .after("tipo_arquivo", kind.to_uppercase())
                    .after("tamanho", bytes.len() as u64)
                    .after("sha256", sha.as_str())
                    .after("convencao", conv.as_str()),
            )
            .await?;
            Ok((
                "Arquivo recebido e posto na fila de leitura. A prévia aparece nesta tela quando a leitura terminar; você pode sair e voltar depois. A planilha não mudou.".into(),
                Some(id),
            ))
        }
        ImportStep::SetMapping {
            import_id,
            mapping,
            numeric_convention,
        } => {
            let import = own_import(tx, actor, tenant, r, import_id).await?;
            if import.status != "ready" {
                return Err(import_unavailable());
            }
            let conv = convention(numeric_convention)?;
            let columns: Vec<String> = import
                .titles
                .as_deref()
                .and_then(|t| serde_json::from_str(t).ok())
                .unwrap_or_default();
            let mut chosen = Mapping::new();
            let mut used = BTreeSet::new();
            for m in mapping {
                let field =
                    Field::parse(&m.field).ok_or_else(|| input("Escolha os campos pela lista."))?;
                let Some(column) = m.column else { continue };
                let column = column as usize;
                if column >= columns.len().max(1) || !used.insert(column) {
                    return Err(input(
                        "Cada coluna do arquivo vai para um campo só. Confira as escolhas.",
                    ));
                }
                if chosen.insert(field, column).is_some() {
                    return Err(input("Cada campo recebe uma coluna só."));
                }
            }
            done(
                tx.sheet_import_set_mapping(
                    tenant,
                    import.id,
                    &mapping_json(&chosen),
                    conv.as_str(),
                )
                .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_sheet_import_mapped", import.id)
                    .after("mapeamento", mapping_text(&chosen))
                    .after("convencao", conv.as_str()),
            )
            .await?;
            Ok((
                "Mapeamento gravado. A prévia foi refeita com as colunas escolhidas; a planilha não mudou.".into(),
                Some(import.id),
            ))
        }
        ImportStep::Exclude {
            import_id,
            lines,
            excluded,
        } => {
            let import = own_import(tx, actor, tenant, r, import_id).await?;
            if import.status != "ready" {
                return Err(import_unavailable());
            }
            if lines.is_empty() || lines.len() > 15_000 {
                return Err(input("Escolha de 1 a 15.000 linhas."));
            }
            // As linhas abaixo das escolhidas (pela numeração do arquivo) vão junto.
            let stored = tx.sheet_import_rows(tenant, import.id).await?;
            let sheet = Sheet::load(tx, tenant, r.id).await?;
            let target = target_of(tx, tenant, &sheet).await?;
            let mapping = mapping_of(import.mapping.as_deref());
            let conv =
                NumericConvention::parse(&import.convention).unwrap_or(NumericConvention::PtBr);
            let mut all = vec![Row {
                number: 0,
                cells: vec![],
            }];
            all.extend(rows_of(&stored, false));
            let tree: Vec<(u32, Option<u32>)> =
                format::analyze_file(&all, 0, &mapping, conv, import.file_kind == "xlsx", &target)
                    .map(|a| {
                        a.lines
                            .iter()
                            .map(|l| (l.line, l.payload.parent_line))
                            .collect()
                    })
                    .unwrap_or_default();
            let known: BTreeSet<u32> = stored.iter().map(|s| s.line.max(0) as u32).collect();
            let chosen: BTreeSet<u32> = lines
                .iter()
                .copied()
                .filter(|l| known.contains(l))
                .collect();
            if chosen.is_empty() {
                return Err(input("As linhas escolhidas não estão neste lote."));
            }
            let all_lines: Vec<i32> = format::with_descendants(&tree, &chosen)
                .into_iter()
                .map(|l| l as i32)
                .collect();
            let changed = match tx
                .sheet_import_exclude(tenant, import.id, &all_lines, *excluded)
                .await?
            {
                Ok(n) => n,
                Err(s) => return Err(done(s).err().unwrap_or_else(refused)),
            };
            protection::record(
                tx,
                tenant,
                actor.id,
                audit(
                    if *excluded {
                        "budget_sheet_import_rows_excluded"
                    } else {
                        "budget_sheet_import_rows_restored"
                    },
                    import.id,
                )
                .after("linhas", changed),
            )
            .await?;
            Ok((
                if *excluded {
                    format!(
                        "{changed} {} da importação, contando as linhas que ficam abaixo de um nível excluído. Elas não entram na planilha; a prévia foi refeita.",
                        if changed == 1 {
                            "linha excluída"
                        } else {
                            "linhas excluídas"
                        }
                    )
                } else {
                    format!(
                        "{changed} {} à importação. A prévia foi refeita.",
                        if changed == 1 {
                            "linha devolvida"
                        } else {
                            "linhas devolvidas"
                        }
                    )
                },
                Some(import.id),
            ))
        }
        ImportStep::Discard { import_id } => {
            let import = own_import(tx, actor, tenant, r, import_id).await?;
            if !matches!(import.status.as_str(), "queued" | "ready" | "failed") {
                return Err(import_unavailable());
            }
            done(tx.sheet_import_discard(tenant, import.id, actor.id).await?)?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_sheet_import_discarded", import.id),
            )
            .await?;
            Ok((
                "Lote descartado. Nada foi importado e a planilha não mudou.".into(),
                Some(import.id),
            ))
        }
        ImportStep::Confirm {
            import_id,
            preview_hash,
        } => {
            let import = own_import(tx, actor, tenant, r, import_id).await?;
            if import.status != "ready" {
                return Err(conflict(
                    "import_decided",
                    "Este lote não está pronto para importar: ele ainda está na fila, foi recusado, já foi importado ou foi descartado. Confira a situação do lote. Nada foi gravado.",
                ));
            }
            if r.version != expected_version {
                return Err(version_conflict());
            }
            let sheet = Sheet::load(tx, tenant, r.id).await?;
            let c = compute(tx, tenant, r, &import, &sheet).await?;
            if c.hash != *preview_hash {
                return Err(conflict(
                    "import_preview_changed",
                    "A prévia mudou depois que você a viu (mapeamento, linhas excluídas ou planilha). Confira a prévia atual e confirme de novo. Nada foi importado.",
                ));
            }
            if !c.missing.is_empty() {
                return Err(input(format!(
                    "Escolha a coluna de {}.",
                    c.missing
                        .iter()
                        .map(|f| f.header())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            let a = match (&c.analysis, &c.problem) {
                (Some(a), _) => a,
                (None, Some(p)) => return Err(input(p.clone())),
                (None, None) => return Err(refused()),
            };
            let (inserts, updates, _, rejected, _) = counts(a);
            if rejected > 0 {
                return Err(AuthError::new(
                    AuthErrorKind::InvalidInput,
                    "import_rejected_rows",
                    format!(
                        "Nenhuma linha foi importada: {rejected} {} rejeitada{}. A prévia mostra a célula e o motivo de cada uma. Corrija o arquivo e envie de novo, ou exclua essas linhas da importação.",
                        if rejected == 1 {
                            "linha está"
                        } else {
                            "linhas estão"
                        },
                        if rejected == 1 { "" } else { "s" }
                    ),
                ));
            }
            if inserts + updates == 0 {
                return Err(input(
                    "Nada a importar: todas as linhas já estão iguais na revisão.",
                ));
            }
            let before_total = sheet.totals()?.revision_total;
            let summary_counts = write_lines(tx, actor, tenant, r, &sheet, a).await?;
            done(
                tx.budget_revision_advance(tenant, r.id, r.version, actor.id)
                    .await?,
            )?;
            let op = Uuid::new_v4();
            let summary = format!(
                "Importação de planilha: {} serviços incluídos, {} alterados, {} níveis",
                summary_counts.0, summary_counts.1, summary_counts.2
            );
            done(
                tx.budget_operation_insert(
                    tenant, op, r.id, "import", &summary, r.version, "null", actor.id,
                )
                .await?,
            )?;
            let after_total = Sheet::load(tx, tenant, r.id)
                .await?
                .totals()?
                .revision_total;
            if after_total != c.total_after {
                // A soma gravada difere da prévia: nada é aplicado.
                return Err(refused());
            }
            let applied = json!({
                "servicos_incluidos": summary_counts.0,
                "servicos_alterados": summary_counts.1,
                "niveis": summary_counts.2,
                "total_antes": before_total.fixed_text(2).unwrap_or_default(),
                "total_depois": after_total.fixed_text(2).unwrap_or_default(),
            });
            done(
                tx.sheet_import_apply(
                    tenant,
                    import.id,
                    op,
                    r.version + 1,
                    &applied.to_string(),
                    actor.id,
                )
                .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("budget_sheet_imported", "budget_revision", Some(r.id))
                    .scope(Some(b.id))
                    .versions(Some(r.version), r.version + 1)
                    .after("politica_orcamento", rules::BUDGET_POLICY)
                    .after("formato", FORMAT)
                    .after("sha256", import.file_sha256.as_str())
                    .after("operacao", summary.as_str())
                    .after("servicos_incluidos", summary_counts.0)
                    .after("servicos_alterados", summary_counts.1)
                    .after("niveis", summary_counts.2)
                    .before("total", before_total.fixed_text(2).unwrap_or_default())
                    .after("total", after_total.fixed_text(2).unwrap_or_default()),
            )
            .await?;
            Ok((
                format!(
                    "Importação aplicada de uma vez: {} serviços incluídos, {} alterados e {} níveis incluídos ou renomeados. Total da revisão de {} para {}. Linhas que não estavam no arquivo continuam como estavam. Para corrigir, altere a planilha ou importe um arquivo corrigido; o Desfazer não se aplica a importações.",
                    summary_counts.0,
                    summary_counts.1,
                    summary_counts.2,
                    money(before_total),
                    money(after_total)
                ),
                Some(import.id),
            ))
        }
    }
}

/// Grava inclusões e alterações da análise. Devolve (serviços incluídos, serviços
/// alterados, níveis incluídos ou renomeados).
async fn write_lines(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    sheet: &Sheet,
    a: &Analysis,
) -> Result<(u64, u64, u64), AuthError> {
    let mut node_of_line: BTreeMap<u32, Uuid> = BTreeMap::new();
    let mut next_node: BTreeMap<Option<Uuid>, i32> = BTreeMap::new();
    let mut next_item: BTreeMap<Uuid, i32> = BTreeMap::new();
    let parent_of = |l: &format::Line, map: &BTreeMap<u32, Uuid>| -> Option<Uuid> {
        l.payload
            .parent_line
            .and_then(|p| map.get(&p).copied())
            .or(l.payload.parent_node)
    };
    // Níveis existentes casados ficam com o próprio identificador.
    for l in &a.lines {
        if let (Some(t), Some(level)) = (l.payload.target, l.payload.level)
            && level != Level::Service
        {
            node_of_line.insert(l.line, t);
        }
    }
    let mut nodes_written = 0_u64;
    for kind in [Level::Group, Level::Stage, Level::Substage] {
        let mut ids = vec![];
        for l in a
            .lines
            .iter()
            .filter(|l| l.payload.level == Some(kind) && l.action == Action::Insert)
        {
            let parent = if kind == Level::Group {
                None
            } else {
                Some(parent_of(l, &node_of_line).ok_or_else(refused)?)
            };
            let position = next_node
                .entry(parent)
                .or_insert_with(|| sheet.next_node_position(parent) - 1);
            *position += 1;
            let id = Uuid::new_v4();
            node_of_line.insert(l.line, id);
            ids.push((id, parent, *position, l));
        }
        let rows: Vec<NodeRow<'_>> = ids
            .iter()
            .map(|(id, parent, position, l)| NodeRow {
                id: *id,
                kind: kind.node_kind().map_or("group", NodeKind::as_str),
                parent: *parent,
                position: *position,
                service_group: l.payload.group,
                title: &l.payload.text,
            })
            .collect();
        nodes_written += rows.len() as u64;
        done(
            tx.budget_nodes_insert_many(tenant, r.id, &rows, actor.id)
                .await?,
        )?;
    }
    let renames: Vec<(Uuid, &str)> = a
        .lines
        .iter()
        .filter(|l| l.payload.level != Some(Level::Service) && l.action == Action::Update)
        .filter_map(|l| l.payload.target.map(|t| (t, l.payload.text.as_str())))
        .collect();
    nodes_written += renames.len() as u64;
    done(tx.budget_nodes_rename_many(tenant, &renames).await?)?;
    let mut items = vec![];
    for l in a
        .lines
        .iter()
        .filter(|l| l.payload.level == Some(Level::Service) && l.action == Action::Insert)
    {
        let node = parent_of(l, &node_of_line).ok_or_else(refused)?;
        let position = next_item
            .entry(node)
            .or_insert_with(|| sheet.next_item_position(node) - 1);
        *position += 1;
        items.push(ItemRow {
            id: Uuid::new_v4(),
            revision_id: r.id,
            node_id: node,
            position: *position,
            code: &l.payload.code,
            description: &l.payload.text,
            unit: &l.payload.unit,
            quantity: &l.payload.quantity,
            unit_price: &l.payload.unit_price,
            line_total: &l.payload.total,
            origin_kind: "manual",
            origin_edition_id: None,
            origin_item_id: None,
            origin_revision_id: None,
        });
    }
    done(
        tx.budget_items_insert_many(tenant, &items, actor.id)
            .await?,
    )?;
    let updates: Vec<ItemValues<'_>> = a
        .lines
        .iter()
        .filter(|l| l.payload.level == Some(Level::Service) && l.action == Action::Update)
        .filter_map(|l| {
            l.payload.target.map(|t| ItemValues {
                id: t,
                description: &l.payload.text,
                quantity: &l.payload.quantity,
                unit_price: &l.payload.unit_price,
                line_total: &l.payload.total,
            })
        })
        .collect();
    done(tx.budget_items_update_many(tenant, &updates).await?)?;
    Ok((items.len() as u64, updates.len() as u64, nodes_written))
}

/// Arquivo exportado.
pub struct SheetExportFile {
    pub file_name: String,
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

fn file_stem(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .take(60)
        .collect();
    let clean = clean.trim_matches('_').to_owned();
    if clean.is_empty() {
        "Orcamento".into()
    } else {
        clean
    }
}

/// Monta o arquivo da exportação. Função pura sobre a revisão já carregada.
pub(crate) fn export_bytes(
    target: &Target,
    meta: &Meta,
    kind: Kind,
    convention: NumericConvention,
) -> Result<Vec<u8>, AuthError> {
    let table = format::export_table(target);
    let total = target.total().map_err(|_| rule(BudgetError::Overflow))?;
    let data_hash = sha256_hex(format::data_text(&table).as_bytes());
    let mut pairs = format::meta_pairs(meta, target.items.len(), total, &data_hash);
    match kind {
        Kind::Xlsx => {
            let data: Vec<Vec<sheetio::Out>> = table
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    row.iter()
                        .map(|v| match (i, v) {
                            (0, ExportValue::Text(t)) => sheetio::Out::Header(t.clone()),
                            _ => format::xlsx_value(v),
                        })
                        .collect()
                })
                .collect();
            let meta_rows: Vec<Vec<sheetio::Out>> =
                std::iter::once(vec![
                    sheetio::Out::Header("Campo".into()),
                    sheetio::Out::Header("Valor".into()),
                ])
                .chain(pairs.iter().map(|(k, v)| {
                    vec![sheetio::Out::Text(k.clone()), sheetio::Out::Text(v.clone())]
                }))
                .collect();
            sheetio::write_xlsx(&[
                (
                    format::DATA_SHEET,
                    data,
                    vec![10, 10, 14, 60, 9, 14, 16, 16, 16, 30, 38],
                ),
                (format::META_SHEET, meta_rows, vec![26, 60]),
            ])
            .map_err(|_| AuthError::unavailable())
        }
        Kind::Csv => {
            pairs.push(("Convenção numérica".into(), convention.as_str().into()));
            // O total dos metadados segue a convenção escolhida, como os valores da tabela.
            let mut rows: Vec<Vec<String>> = pairs
                .into_iter()
                .map(|(k, v)| {
                    let v = if k == "Total (R$)" && convention == NumericConvention::PtBr {
                        format::plain_pt_br(&v)
                    } else {
                        v
                    };
                    vec![format!("#{k}"), v]
                })
                .collect();
            rows.extend(table.iter().map(|row| {
                row.iter()
                    .map(|v| format::csv_value(v, convention))
                    .collect()
            }));
            Ok(sheetio::write_csv(&rows, b';'))
        }
    }
}

impl AuthService {
    /// Exporta a revisão que a pessoa lê, com metadados reconciliáveis. Registra a
    /// emissão na auditoria (formato, versão, serviços, total e resumo do arquivo).
    pub async fn budget_sheet_export(
        &self,
        token: &str,
        budget: &str,
        revision: &str,
        file_format: &str,
        numeric_convention: &str,
    ) -> Result<SheetExportFile, AuthError> {
        self.limit("budgets-export", token, 30, 60).await?;
        let budget_id = uuid(budget)?;
        let revision_id = uuid(revision)?;
        let kind = match file_format {
            "xlsx" => Kind::Xlsx,
            "csv" => Kind::Csv,
            _ => return Err(input("Escolha o formato: XLSX ou CSV.")),
        };
        let conv = convention(numeric_convention)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_budget)?;
        tx.org_set_tenant(tenant).await?;
        let own = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(unavailable_budget)?;
        let org = tx
            .org_get(tenant, false)
            .await?
            .ok_or_else(unavailable_budget)?;
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        let (b, r) = target(&mut tx, &reach, Some(budget_id), Some(revision_id), false).await?;
        let (b, r) = (
            b.ok_or_else(unavailable_budget)?,
            r.ok_or_else(unavailable_budget)?,
        );
        let variation = tx
            .budget_variations(tenant, b.id)
            .await?
            .into_iter()
            .find(|v| v.id == r.variation_id);
        let sheet = Sheet::load(&mut tx, tenant, r.id).await?;
        let target = target_of(&mut tx, tenant, &sheet).await?;
        let meta = Meta {
            organization: org.name.clone(),
            budget: b.title.clone(),
            variation: variation
                .map(|v| format!("{} ({})", v.name, v.work_name))
                .unwrap_or_default(),
            revision: r.sequence,
            version: r.version,
            state: state_label(&r),
            issued_at: format!("{} (horário de Brasília, UTC-3)", local_time(reach.now)),
        };
        let bytes = export_bytes(&target, &meta, kind, conv)?;
        let total = target.total().map_err(|_| rule(BudgetError::Overflow))?;
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new("budget_sheet_exported", "budget_revision", Some(r.id))
                .scope(Some(b.id))
                .after("formato", FORMAT)
                .after(
                    "tipo_arquivo",
                    if kind == Kind::Xlsx { "XLSX" } else { "CSV" },
                )
                .after("convencao", conv.as_str())
                .after("versao", r.version)
                .after("servicos", target.items.len() as u64)
                .after("total", total.fixed_text(2).unwrap_or_default())
                .after("sha256", sha256_hex(&bytes)),
        )
        .await?;
        tx.commit().await?;
        let extension = if kind == Kind::Xlsx { "xlsx" } else { "csv" };
        Ok(SheetExportFile {
            file_name: format!(
                "{}_revisao_{}_versao_{}.{extension}",
                file_stem(&b.title),
                r.sequence,
                r.version
            ),
            media_type: if kind == Kind::Xlsx {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            } else {
                "text/csv; charset=utf-8"
            },
            bytes,
        })
    }
}

impl AuthService {
    /// Relatório completo da prévia de um lote pronto, em CSV: cada linha do arquivo com
    /// o resultado, os problemas, os avisos e as alterações (revisão 019, M8). Só quem
    /// enviou o lote, enquanto ainda lê a revisão; nada é gravado.
    pub async fn budget_sheet_import_report(
        &self,
        token: &str,
        import: &str,
    ) -> Result<SheetExportFile, AuthError> {
        // Balde próprio (revisão 020, N5), separado do da exportação.
        self.limit("budgets-import-report", token, 30, 60).await?;
        let import_id = uuid(import)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_budget)?;
        tx.org_set_tenant(tenant).await?;
        let own = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(unavailable_budget)?;
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        let import = tx
            .sheet_import(tenant, import_id, false)
            .await?
            .filter(|i| i.created_by == actor.id)
            .ok_or_else(unavailable_budget)?;
        if import.status != "ready" {
            return Err(import_unavailable());
        }
        let (_, r) = target(
            &mut tx,
            &reach,
            Some(import.budget_id),
            Some(import.revision_id),
            false,
        )
        .await?;
        let r = r.ok_or_else(unavailable_budget)?;
        let sheet = Sheet::load(&mut tx, tenant, r.id).await?;
        let c = compute(&mut tx, tenant, &r, &import, &sheet).await?;
        let mut rows: Vec<Vec<String>> = vec![
            vec![format!(
                "Prévia da importação do arquivo {} (SHA-256 {}), versão {} da revisão. Nada foi importado por este relatório.",
                import.file_name, import.file_sha256, r.version
            )],
            [
                "Linha",
                "Item",
                "Nível",
                "Resultado",
                "Conteúdo",
                "Problemas",
                "Alterações",
                "Avisos",
            ]
            .map(str::to_owned)
            .to_vec(),
        ];
        let joined = |v: Vec<String>| v.join(" | ");
        if let Some(a) = &c.analysis {
            for l in &a.lines {
                rows.push(vec![
                    l.line.to_string(),
                    l.item.clone(),
                    level_label(l.payload.level),
                    action_label(l.action).to_owned(),
                    if l.payload.code.is_empty() {
                        l.payload.text.clone()
                    } else {
                        format!("{} {}", l.payload.code, l.payload.text)
                    },
                    joined(
                        l.issues
                            .iter()
                            .map(|n| format!("{} ({}): {}", n.cell, n.column, n.message))
                            .collect(),
                    ),
                    joined(
                        l.changes
                            .iter()
                            .map(|ch| format!("{}: {} → {}", ch.field, ch.before, ch.after))
                            .collect(),
                    ),
                    joined(
                        l.warnings
                            .iter()
                            .map(|n| format!("{} ({}): {}", n.cell, n.column, n.message))
                            .collect(),
                    ),
                ]);
            }
        } else if let Some(problem) = &c.problem {
            rows.push(vec![
                String::new(),
                String::new(),
                String::new(),
                problem.clone(),
            ]);
        }
        for line in &c.excluded {
            rows.push(vec![
                line.to_string(),
                String::new(),
                String::new(),
                "Excluída da importação".to_owned(),
            ]);
        }
        for note in file_notes(import.sheet_notes.as_deref(), &c.mapping) {
            rows.push(vec![
                String::new(),
                String::new(),
                String::new(),
                "Aviso do arquivo".to_owned(),
                note,
            ]);
        }
        let bytes = sheetio::write_csv(&rows, b';');
        // Revisão 020, N5: o relatório traz o conteúdo do arquivo; o download fica no
        // histórico como a exportação, sem o conteúdo.
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new(
                "budget_sheet_import_report_downloaded",
                "budget_sheet_import",
                Some(import.id),
            )
            .scope(Some(import.budget_id))
            .after("formato", FORMAT)
            .after("revisao", r.sequence)
            .after("versao", r.version)
            .after("linhas", rows.len().saturating_sub(2) as u64)
            .after("sha256", import.file_sha256.as_str())
            .after("sha256_relatorio", sha256_hex(&bytes)),
        )
        .await?;
        tx.commit().await?;
        Ok(SheetExportFile {
            file_name: format!("previa_importacao_{}.csv", import.id.simple()),
            media_type: "text/csv; charset=utf-8",
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canteiro_domain::budget::{Item, Node};

    /// Revisão fictícia com `services` serviços: 10 grupos, 5 etapas por grupo, 4
    /// subetapas por etapa; serviços em etapas e subetapas, com valores de 0 a 6 casas e
    /// alguns com mais de 15 dígitos significativos.
    fn sample(services: usize) -> Target {
        let mut nodes = vec![];
        let mut groups = BTreeMap::new();
        groups.insert("SG-01".to_owned(), (Uuid::from_u128(7), true));
        let mut holders = vec![];
        for g in 0..10_u128 {
            let gid = Uuid::from_u128(1_000 + g);
            nodes.push((
                gid,
                NodeKind::Group,
                None,
                g as u32 + 1,
                format!("Grupo fictício {g}"),
            ));
            for s in 0..5_u128 {
                let sid = Uuid::from_u128(10_000 + g * 100 + s);
                nodes.push((
                    sid,
                    NodeKind::Stage,
                    Some(gid),
                    s as u32 + 1,
                    format!("Etapa {g}.{s}"),
                ));
                holders.push(sid);
                for k in 0..4_u128 {
                    let kid = Uuid::from_u128(100_000 + g * 1000 + s * 10 + k);
                    nodes.push((
                        kid,
                        NodeKind::Substage,
                        Some(sid),
                        k as u32 + 1,
                        format!("Subetapa {g}.{s}.{k}"),
                    ));
                    holders.push(kid);
                }
            }
        }
        let units = MeasureUnit::ALL;
        let mut items = vec![];
        for n in 0..services {
            let node = holders[n % holders.len()];
            let q = match n % 5 {
                0 => format!("{}", n % 997 + 1),
                1 => format!("{}.5", n % 300),
                2 => format!("{}.123456", n % 50),
                3 => "0.000001".to_owned(),
                _ => format!("1234.{:02}", n % 100),
            };
            let p = match n % 7 {
                0 => format!("{}.99", n % 1000),
                1 => "0.335".to_owned(),
                2 => "12345678901.123456".to_owned(),
                3 => "0".to_owned(),
                _ => format!("{}", n % 50_000),
            };
            let (qd, pd) = (dec(&q), dec(&p));
            let total = rules::line_total(Quantity::new(qd).unwrap(), UnitPrice::new(pd).unwrap())
                .unwrap()
                .value();
            items.push(TargetItem {
                id: Uuid::from_u128(10_000_000 + n as u128),
                node,
                code: format!("S-{n:05}"),
                description: if n % 11 == 0 {
                    format!("=SOMA(A{n}) fictício; \"aspas\"")
                } else {
                    format!("Serviço fictício {n}")
                },
                unit: units[n % units.len()].symbol().to_owned(),
                quantity: qd,
                unit_price: pd,
                total,
                origin: "Manual".into(),
                number: String::new(),
            });
        }
        let domain_nodes: Vec<Node> = nodes
            .iter()
            .map(|(id, kind, parent, position, _)| Node {
                id: id.to_string(),
                kind: *kind,
                parent: parent.map(|p| p.to_string()),
                position: *position,
            })
            .collect();
        let domain_items: Vec<Item> = items
            .iter()
            .enumerate()
            .map(|(i, it)| Item {
                id: it.id.to_string(),
                node: it.node.to_string(),
                position: i as u32 + 1,
                quantity: Quantity::new(it.quantity).unwrap(),
                unit_price: UnitPrice::new(it.unit_price).unwrap(),
            })
            .collect();
        let numbers = rules::numbering(&domain_nodes, &domain_items);
        for it in &mut items {
            it.number = numbers[&it.id.to_string()].clone();
        }
        Target {
            nodes: nodes
                .into_iter()
                .map(|(id, kind, parent, _, title)| TargetNode {
                    id,
                    kind,
                    parent,
                    title,
                    group_code: (kind == NodeKind::Group).then(|| "SG-01".to_owned()),
                    number: numbers[&id.to_string()].clone(),
                })
                .collect(),
            items,
            groups,
        }
    }

    fn meta() -> Meta {
        Meta {
            organization: "Empresa Fictícia".into(),
            budget: "Orçamento de teste".into(),
            variation: "Variação 1 (Obra fictícia)".into(),
            revision: 1,
            version: 7,
            state: "Em conferência".into(),
            issued_at: "24/12/2026 10:00".into(),
        }
    }

    fn reread(
        bytes: &[u8],
        kind: &str,
        convention: NumericConvention,
        target: &Target,
    ) -> Analysis {
        let parsed = read_file(kind, bytes).expect("leitura");
        assert!(format::missing(&parsed.mapping).is_empty());
        let mut rows = vec![Row {
            number: parsed.header_line,
            cells: vec![],
        }];
        rows.extend(parsed.rows);
        format::analyze_file(
            &rows,
            0,
            &parsed.mapping,
            convention,
            kind == "xlsx",
            target,
        )
        .expect("análise")
    }

    /// Critério 4: exportar e reimportar conserva hierarquia, unidades, quantidades,
    /// preços e totais em 10.000 serviços, em XLSX e nas duas convenções de CSV.
    #[test]
    fn ten_thousand_services_round_trip_in_xlsx_and_csv() {
        let original = sample(10_000);
        let total = original.total().unwrap();
        let empty = Target {
            groups: original.groups.clone(),
            ..Target::default()
        };
        for (kind, file, convention) in [
            ("xlsx", Kind::Xlsx, NumericConvention::PtBr),
            // Revisão 019 (M4): o XLSX volta também com a convenção de ponto, inclusive
            // os valores de mais de 15 dígitos gravados como texto.
            ("xlsx", Kind::Xlsx, NumericConvention::Canonical),
            ("csv", Kind::Csv, NumericConvention::PtBr),
            ("csv", Kind::Csv, NumericConvention::Canonical),
        ] {
            let bytes = export_bytes(&original, &meta(), file, convention).unwrap();
            // Cópia para conferência por outro programa, só quando pedida (evidência).
            if let Ok(dir) = std::env::var("CANTEIRO_SHEET_SAMPLE_DIR") {
                let name = format!("amostra-10000-{}.{kind}", convention.as_str());
                std::fs::write(std::path::Path::new(&dir).join(name), &bytes).unwrap();
            }
            // Reimportar na mesma revisão: nada muda, nada fica de fora.
            let same = reread(&bytes, kind, convention, &original);
            assert_eq!(same.lines.len(), 10_000 + original.nodes.len(), "{kind}");
            let changed: Vec<_> = same
                .lines
                .iter()
                .filter(|l| l.action != Action::Unchanged)
                .take(3)
                .map(|l| (l.line, l.issues.clone(), l.changes.clone()))
                .collect();
            assert!(changed.is_empty(), "{kind} {convention:?}: {changed:?}");
            assert_eq!(same.absent, 0);
            // Importar numa revisão vazia: tudo entra, com a mesma estrutura e os mesmos
            // valores exatos.
            let fresh = reread(&bytes, kind, convention, &empty);
            let rejected: Vec<_> = fresh
                .lines
                .iter()
                .filter(|l| l.action != Action::Insert)
                .take(3)
                .map(|l| (l.line, l.issues.clone()))
                .collect();
            assert!(rejected.is_empty(), "{kind}: {rejected:?}");
            let by_line: BTreeMap<u32, &format::Line> =
                fresh.lines.iter().map(|l| (l.line, l)).collect();
            let mut sum = ExactDecimal::ZERO;
            let node_by_title: BTreeMap<&str, &TargetNode> = original
                .nodes
                .iter()
                .map(|n| (n.title.as_str(), n))
                .collect();
            for (l, item) in fresh
                .lines
                .iter()
                .filter(|l| l.payload.level == Some(Level::Service))
                .zip(
                    original
                        .items
                        .iter()
                        .filter(|_| true)
                        .collect::<Vec<_>>()
                        .iter()
                        .copied()
                        .sorted_by_number(),
                )
            {
                assert_eq!(l.payload.code, item.code);
                assert_eq!(l.payload.text, item.description);
                assert_eq!(l.payload.unit, item.unit);
                assert_eq!(dec(&l.payload.quantity), item.quantity);
                assert_eq!(dec(&l.payload.unit_price), item.unit_price);
                assert_eq!(dec(&l.payload.total), item.total);
                let parent = by_line[&l.payload.parent_line.unwrap()];
                assert_eq!(node_by_title[parent.payload.text.as_str()].id, item.node);
                sum = sum.checked_add(dec(&l.payload.total)).unwrap();
            }
            assert_eq!(sum, total, "{kind}");
        }
    }

    trait ByNumber<'a> {
        fn sorted_by_number(self) -> Vec<&'a TargetItem>;
    }
    impl<'a> ByNumber<'a> for std::iter::Copied<std::slice::Iter<'_, &'a TargetItem>> {
        fn sorted_by_number(self) -> Vec<&'a TargetItem> {
            let mut v: Vec<&TargetItem> = self.collect();
            v.sort_by_key(|i| {
                i.number
                    .split('.')
                    .map(|s| s.parse::<u32>().unwrap())
                    .collect::<Vec<_>>()
            });
            v
        }
    }

    #[test]
    fn exported_metadata_carries_version_filter_total_and_issue_date() {
        let original = sample(30);
        let bytes = export_bytes(&original, &meta(), Kind::Xlsx, NumericConvention::PtBr).unwrap();
        let book = sheetio::read_xlsx(&bytes, format::META_SHEET, &limits()).unwrap();
        let pairs: BTreeMap<String, String> = book
            .rows
            .iter()
            .skip(1)
            .map(|r| (format::plain(&r.cells[0]), format::plain(&r.cells[1])))
            .collect();
        assert_eq!(pairs["Formato"], FORMAT);
        assert_eq!(pairs["Versão da revisão"], "7");
        assert_eq!(pairs["Serviços"], "30");
        assert_eq!(
            pairs["Total (R$)"],
            original.total().unwrap().fixed_text(2).unwrap()
        );
        assert_eq!(pairs["Emitido em"], "24/12/2026 10:00");
        assert!(pairs["Filtro"].contains("Todos"));
        assert_eq!(pairs["SHA-256 dos dados"].len(), 64);
        let csv = String::from_utf8(
            export_bytes(&original, &meta(), Kind::Csv, NumericConvention::PtBr).unwrap(),
        )
        .unwrap();
        assert!(csv.contains("#Formato;C360-ORCAMENTO-1"));
        assert!(csv.contains("#Convenção numérica;pt_br"));
        // Texto que uma planilha leria como fórmula sai neutralizado.
        assert!(
            csv.contains(";\"'=SOMA(A0) fictício; \"\"aspas\"\"\";"),
            "{csv}"
        );
    }

    #[test]
    fn stored_cells_keep_text_and_formula_markers() {
        for cell in [
            Cell::Empty,
            Cell::Text("1.234,56".into()),
            Cell::Number("1.5E-7".into()),
            Cell::Bool(true),
            Cell::Error("#REF!".into()),
            Cell::Formula {
                cached: Some(Box::new(Cell::Number("2".into()))),
                external: false,
            },
            Cell::Formula {
                cached: None,
                external: true,
            },
        ] {
            let json: Value = serde_json::from_str(&cell_json(&cell).to_string()).unwrap();
            assert_eq!(json_cell(&json), cell);
        }
        // Marca adulterada sem indicação de vínculo é tratada como vínculo externo.
        assert_eq!(
            json_cell(&json!({"f": {"n": "1"}})),
            Cell::Formula {
                cached: Some(Box::new(Cell::Number("1".into()))),
                external: true
            }
        );
    }

    #[test]
    fn csv_separator_is_detected_outside_quotes() {
        assert_eq!(csv_delimiter(b"#Formato;x\nItem;Nivel;Codigo\n"), b';');
        assert_eq!(csv_delimiter(b"\"a;b\",c,d\n"), b',');
        assert_eq!(csv_delimiter(b"a\tb\tc\n"), b'\t');
        assert_eq!(csv_delimiter(b"sozinho\n"), b';');
    }

    // Revisão 019 (M3): na leitura do arquivo, linha de dados com # na coluna A depois do
    // cabeçalho é guardada, e não descartada como metadado.
    #[test]
    fn hash_rows_after_the_header_are_kept_by_the_reader() {
        let file = "#Formato;C360\nCódigo;Item;Nível;Descrição;Unidade;Quantidade;Preço unitário (R$)\n;1;Grupo;G\n#12;1.1.1;Serviço;S;m;1;2\n";
        let parsed = read_file("csv", file.as_bytes()).unwrap();
        assert_eq!(
            parsed.rows.iter().map(|r| r.number).collect::<Vec<_>>(),
            vec![3, 4]
        );
    }
}

/// Ponto de corrida usado só pelos testes (revisão 020, N3): a próxima conferência de lote
/// aberto da revisão informada não vê o lote já gravado, como se o outro envio tivesse
/// gravado entre a consulta e a inclusão.
#[cfg(test)]
pub(crate) mod races {
    use std::{
        collections::BTreeSet,
        sync::{Mutex, OnceLock},
    };
    use uuid::Uuid;

    fn armed() -> &'static Mutex<BTreeSet<Uuid>> {
        static A: OnceLock<Mutex<BTreeSet<Uuid>>> = OnceLock::new();
        A.get_or_init(Default::default)
    }
    pub(crate) fn skip_open_check(revision: Uuid) {
        armed().lock().unwrap().insert(revision);
    }
    pub(crate) fn open_check_skipped(revision: Uuid) -> bool {
        armed().lock().unwrap().remove(&revision)
    }
}
