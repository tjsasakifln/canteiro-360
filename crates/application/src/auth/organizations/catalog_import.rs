//! Leitura e conferência do arquivo `C360-CATALOGO-1` (issue 16; decisão 0014, C9).
//!
//! CSV em UTF-8, separador `;`, aspas no padrão RFC 4180, cabeçalho fixo
//! `codigo;descricao;categoria;unidade;preco_unitario`. A convenção numérica é escolhida
//! no envio e nunca adivinhada. Nada aqui grava: o resultado vai inteiro para uma só
//! transação, e nenhuma linha fica consultável antes da disponibilização.
use canteiro_contracts::catalogs::NumericConvention;
use canteiro_contracts::forms::{DecimalKind, parse_decimal_pt_br};
use canteiro_domain::catalog::{
    self as rules, CatalogCategory, EditionItem, FILE_HEADER, UnitConversion,
};
use canteiro_domain::decimal::UnitPrice;
use canteiro_domain::units::MeasureUnit;
use canteiro_persistence::catalogs::RowFields;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::str::FromStr;

pub(super) const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_ROWS: usize = 20_000;
/// Limites das mensagens por linha (revisão 016, B2 e M4). O banco recusa acima de 500
/// caracteres por mensagem e 4.000 por linha (migração 0029).
pub(super) const MAX_PROBLEM_CHARS: usize = 300;
pub(super) const MAX_ROW_PROBLEM_CHARS: usize = 2_000;
const CELL_CHARS: usize = 60;
const LINES_CITED: usize = 3;

/// Célula citada numa mensagem: entre aspas simples, sem escapes, cortada.
fn quoted(cell: &str) -> String {
    let clean: String = cell
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() > CELL_CHARS {
        format!("'{}…'", clean.chars().take(CELL_CHARS).collect::<String>())
    } else {
        format!("'{clean}'")
    }
}

/// Número com separador de milhar brasileiro.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Corta a mensagem no limite, sem partir caractere.
fn bounded(message: String) -> String {
    if message.chars().count() <= MAX_PROBLEM_CHARS {
        message
    } else {
        let mut cut: String = message.chars().take(MAX_PROBLEM_CHARS - 1).collect();
        cut.push('…');
        cut
    }
}

/// Falha que impede ler o arquivo como um todo. Fica registrada sem nenhuma linha.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FileFailure {
    Encoding,
    Header,
    Empty,
    TooManyRows,
    Columns,
}

impl FileFailure {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Encoding => "encoding",
            Self::Header => "header",
            Self::Empty => "empty",
            Self::TooManyRows => "too_many_rows",
            Self::Columns => "columns",
        }
    }
    pub(super) fn text(code: &str) -> &'static str {
        match code {
            "encoding" => {
                "O arquivo não está em UTF-8. Salve a planilha como CSV UTF-8 e envie de novo."
            }
            "header" => {
                "A primeira linha precisa ser exatamente codigo;descricao;categoria;unidade;preco_unitario, separada por ponto e vírgula."
            }
            "empty" => "O arquivo não tem linhas de itens depois do cabeçalho.",
            "too_many_rows" => {
                "O arquivo passa de 20.000 itens. Divida a base em edições por categoria ou local."
            }
            "columns" => {
                "Há aspas sem fechamento no arquivo. Confira as descrições que usam aspas."
            }
            _ => "O arquivo não pôde ser lido.",
        }
    }
}

/// Resultado da conferência: linhas para gravar, contagens e hash do conteúdo válido.
#[derive(Debug)]
pub(super) struct Checked {
    pub rows: Vec<RowFields>,
    pub errors: usize,
    pub hash: Option<[u8; 32]>,
}

/// Unidade e categoria das edições já disponibilizadas, por código.
pub(super) type Published = BTreeMap<String, Vec<(CatalogCategory, MeasureUnit)>>;

struct Record {
    line: usize,
    raw: String,
    cells: Vec<String>,
}

/// Separa registros e células. Aspas permitem `;` dentro da célula; `""` é aspa literal.
fn records(text: &str) -> Result<Vec<Record>, FileFailure> {
    let mut out = Vec::new();
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut raw = String::new();
    let mut quoted = false;
    let mut line = 1;
    let mut start = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                    raw.push_str("\"\"");
                } else {
                    quoted = false;
                    raw.push('"');
                }
            } else {
                if c == '\n' {
                    line += 1;
                }
                cell.push(c);
                raw.push(c);
            }
            continue;
        }
        match c {
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
                raw.push('"');
            }
            ';' => {
                cells.push(std::mem::take(&mut cell));
                raw.push(';');
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                cells.push(std::mem::take(&mut cell));
                out.push(Record {
                    line: start,
                    raw: std::mem::take(&mut raw),
                    cells: std::mem::take(&mut cells),
                });
                line += 1;
                start = line;
            }
            other => {
                cell.push(other);
                raw.push(other);
            }
        }
    }
    if quoted {
        return Err(FileFailure::Columns);
    }
    if !cell.is_empty() || !cells.is_empty() || !raw.is_empty() {
        cells.push(cell);
        out.push(Record {
            line: start,
            raw,
            cells,
        });
    }
    Ok(out)
}

fn canonical_hint(text: &str) -> String {
    format!(
        "Preço {}: na convenção escolhida o decimal usa ponto, sem separador de milhar e com até 6 casas, como 1234.56.",
        quoted(text)
    )
}

fn price(text: &str, convention: NumericConvention) -> Result<Option<UnitPrice>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let canonical = match convention {
        NumericConvention::PtBr => parse_decimal_pt_br(text, DecimalKind::UnitPrice)
            .map(|p| p.canonical)
            .map_err(|e| format!("Preço {}: {}", quoted(text), e.message))?,
        NumericConvention::Canonical => {
            if text.contains(',') || text.starts_with('+') {
                return Err(canonical_hint(text));
            }
            text.to_owned()
        }
    };
    let value = UnitPrice::from_str(&canonical).map_err(|e| match convention {
        NumericConvention::Canonical => canonical_hint(text),
        NumericConvention::PtBr => format!("Preço {}: {e}", quoted(text)),
    })?;
    rules::reference_price(Some(value)).map_err(|e| e.to_string())
}

/// Confere o arquivo inteiro. `published` traz o que já foi disponibilizado no catálogo;
/// `conversions`, as conversões registradas por código.
pub(super) fn check(
    bytes: &[u8],
    convention: NumericConvention,
    published: &Published,
    conversions: &BTreeMap<String, Vec<UnitConversion>>,
) -> Result<Checked, FileFailure> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| FileFailure::Encoding)?;
    let mut list = records(text)?;
    let header = if list.is_empty() {
        return Err(FileFailure::Header);
    } else {
        list.remove(0)
    };
    let names: Vec<String> = header.cells.iter().map(|c| c.trim().to_owned()).collect();
    if names != FILE_HEADER {
        return Err(FileFailure::Header);
    }
    list.retain(|r| r.cells.iter().any(|c| !c.trim().is_empty()));
    if list.is_empty() {
        return Err(FileFailure::Empty);
    }
    if list.len() > MAX_ROWS {
        return Err(FileFailure::TooManyRows);
    }
    let mut rows: Vec<RowFields> = Vec::with_capacity(list.len());
    let mut seen: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for record in &list {
        let mut row = RowFields {
            line_number: i32::try_from(record.line).unwrap_or(i32::MAX),
            raw: record.raw.chars().take(1000).collect(),
            ..RowFields::default()
        };
        if record.cells.len() != 5 {
            row.problems.push(format!(
                "A linha tem {} colunas; o formato pede 5, separadas por ponto e vírgula.",
                record.cells.len()
            ));
            rows.push(row);
            continue;
        }
        let cell = |i: usize| record.cells[i].trim();
        let code = match rules::item_code(cell(0)) {
            Ok(v) => Some(v),
            Err(e) => {
                row.problems.push(format!("Código: {e}"));
                None
            }
        };
        let description = match rules::item_description(cell(1)) {
            Ok(v) => Some(v),
            Err(e) => {
                row.problems.push(e.to_string());
                None
            }
        };
        let category = CatalogCategory::from_file(cell(2));
        if category.is_none() {
            row.problems.push(format!(
                "Categoria {} não existe. Use material, mao_de_obra, equipamento, servico ou transporte.",
                quoted(cell(2))
            ));
        }
        let unit = rules::file_unit(cell(3));
        if unit.is_none() {
            row.problems.push(format!(
                "Unidade {} não é reconhecida. Use un, m, m², m³, kg, t, L, h, mês, km, t·km ou m³·km (ou m2, m3, mes, tkm, m3km).",
                quoted(cell(3))
            ));
        }
        if let (Some(k), Some(u)) = (category, unit)
            && !k.allows(u)
        {
            row.problems.push(format!(
                "{} aceita somente {}. A linha informa {}.",
                k.label(),
                k.allowed_text(),
                u.symbol()
            ));
        }
        let unit_price = match price(cell(4), convention) {
            Ok(v) => v,
            Err(message) => {
                row.problems.push(message);
                None
            }
        };
        if let (Some(code), Some(k), Some(u)) = (&code, category, unit)
            && let Some(before) = published.get(code)
        {
            if before.iter().any(|(pk, _)| *pk != k) {
                row.problems.push(format!(
                    "O código {code} já foi disponibilizado como {} e aparece agora como {}. Corrija a categoria ou use outro código.",
                    before[0].0.label(),
                    k.label()
                ));
            }
            if let Some((_, previous)) = before.iter().find(|(_, pu)| {
                *pu != u
                    && !conversions
                        .get(code)
                        .is_some_and(|list| list.iter().any(|c| c.links(*pu, u)))
            }) {
                row.problems.push(format!(
                    "O código {code} era {} nas edições anteriores e agora aparece em {}. Registre a conversão entre as unidades ou corrija o arquivo.",
                    previous.symbol(),
                    u.symbol()
                ));
                row.previous_unit = Some(previous.symbol().to_owned());
            }
        }
        if let Some(code) = &code {
            seen.entry(code.clone()).or_default().push(rows.len());
        }
        row.code = code;
        row.description = description;
        row.category = category.map(|k| k.as_str().to_owned());
        row.unit = unit.map(|u| u.symbol().to_owned());
        row.unit_price = unit_price.map(|p| p.to_string());
        rows.push(row);
    }
    // Código repetido: a mensagem cita só as primeiras linhas e quantas faltam, para
    // que um arquivo pequeno não monte mensagens com todas as linhas (revisão 016, B2).
    for (code, indexes) in seen.into_iter().filter(|(_, v)| v.len() > 1) {
        let cited: Vec<String> = indexes
            .iter()
            .take(LINES_CITED)
            .map(|i| rows[*i].line_number.to_string())
            .collect();
        let rest = indexes.len() - cited.len();
        let lines = if rest == 0 {
            match cited.split_last() {
                Some((last, first)) if !first.is_empty() => {
                    format!("{} e {last}", first.join(", "))
                }
                _ => cited.join(", "),
            }
        } else {
            format!("{} e outras {}", cited.join(", "), thousands(rest))
        };
        let message = format!(
            "O código {code} aparece {} vezes no arquivo (linhas {lines}).",
            thousands(indexes.len())
        );
        for i in &indexes {
            rows[*i].problems.push(message.clone());
        }
    }
    for row in &mut rows {
        row.problems.truncate(10);
        let mut used = 0;
        let mut kept = Vec::with_capacity(row.problems.len());
        for message in std::mem::take(&mut row.problems) {
            let message = bounded(message);
            used += message.chars().count();
            if used > MAX_ROW_PROBLEM_CHARS {
                break;
            }
            kept.push(message);
        }
        row.problems = kept;
    }
    let errors = rows.iter().filter(|r| !r.problems.is_empty()).count();
    let hash = (errors == 0).then(|| content_hash(&rows));
    Ok(Checked { rows, errors, hash })
}

/// SHA-256 das linhas canônicas ordenadas por código, unidas por quebra de linha. O banco
/// recalcula o mesmo valor ao concluir a conferência.
pub(super) fn content_hash(rows: &[RowFields]) -> [u8; 32] {
    let mut lines: Vec<String> = rows
        .iter()
        .filter_map(|r| {
            Some(rules::canonical_line(&EditionItem {
                code: r.code.clone()?,
                description: r.description.clone()?,
                category: CatalogCategory::parse(r.category.as_deref()?)?,
                unit: r.unit.as_deref()?.parse().ok()?,
                price: match &r.unit_price {
                    Some(p) => Some(p.parse().ok()?),
                    None => None,
                },
            }))
        })
        .collect();
    lines.sort_unstable_by(|a, b| {
        let key = |s: &String| s.split('|').next().unwrap_or_default().to_owned();
        key(a).as_bytes().cmp(key(b).as_bytes())
    });
    Sha256::digest(lines.join("\n").as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, convention: NumericConvention) -> Checked {
        check(
            text.as_bytes(),
            convention,
            &Published::new(),
            &BTreeMap::new(),
        )
        .unwrap()
    }
    const HEAD: &str = "codigo;descricao;categoria;unidade;preco_unitario\n";

    #[test]
    fn reads_both_conventions_without_guessing() {
        let pt = run(
            &format!(
                "{HEAD}CIM-001;Cimento fictício 50 kg;material;kg;0,85\nAREIA-01;Areia média fictícia;material;m3;1.234,56\nBRITA-01;Brita fictícia;material;m³;\n"
            ),
            NumericConvention::PtBr,
        );
        assert_eq!(pt.errors, 0);
        assert_eq!(pt.rows[0].unit_price.as_deref(), Some("0.850000"));
        assert_eq!(pt.rows[1].unit_price.as_deref(), Some("1234.560000"));
        assert_eq!(pt.rows[1].unit.as_deref(), Some("m³"));
        assert_eq!(pt.rows[2].unit_price, None);
        // A mesma célula na convenção canônica não é reinterpretada.
        let canonical = run(
            &format!(
                "{HEAD}AREIA-01;Areia média fictícia;material;m3;1.234,56\nCIM-001;Cimento fictício;material;kg;0.85\n"
            ),
            NumericConvention::Canonical,
        );
        assert_eq!(canonical.errors, 1);
        assert_eq!(canonical.rows[1].unit_price.as_deref(), Some("0.850000"));
        // Ponto sozinho em pt-BR é ambíguo e recusado.
        let lone = run(
            &format!("{HEAD}CIM-001;Cimento fictício;material;kg;1.234\n"),
            NumericConvention::PtBr,
        );
        assert_eq!(lone.errors, 1);
    }

    #[test]
    fn rejects_zero_negative_scale_units_and_categories() {
        let r = run(
            &format!(
                "{HEAD}A1;Item fictício;material;kg;0\nA2;Item fictício;material;kg;-1,00\nA3;Item fictício;material;kg;0,1234567\nA4;Pedreiro fictício;mao_de_obra;m2;10\nA5;Item fictício;material;kgs;1\nA6;Item fictício;Material;kg;1\nA7;Frete fictício;transporte;tkm;0,5\n"
            ),
            NumericConvention::PtBr,
        );
        assert_eq!(r.errors, 6);
        assert!(r.rows[0].problems[0].contains("Preço zero"));
        assert!(r.rows[3].problems[0].contains("Mão de obra aceita somente h, mês"));
        assert!(r.rows[6].problems.is_empty());
        assert_eq!(r.rows[6].unit.as_deref(), Some("t·km"));
        assert!(r.hash.is_none());
    }

    #[test]
    fn quotes_formulas_duplicates_and_columns() {
        let r = run(
            &format!(
                "{HEAD}\"X-1\";\"=HYPERLINK(\"\"https://exemplo.invalid\"\";\"\"a\"\")\";servico;un;1\nX-2;Desc;servico;un\nX-1;Outra;servico;un;2\n\n"
            ),
            NumericConvention::PtBr,
        );
        assert_eq!(r.rows.len(), 3);
        assert_eq!(
            r.rows[0].description.as_deref(),
            Some("=HYPERLINK(\"https://exemplo.invalid\";\"a\")")
        );
        assert!(r.rows[1].problems[0].contains("5, separadas"));
        assert!(
            r.rows[0]
                .problems
                .iter()
                .any(|p| p.contains("linhas 2 e 4"))
        );
        assert!(
            r.rows[2]
                .problems
                .iter()
                .any(|p| p.contains("linhas 2 e 4"))
        );
        assert_eq!(r.rows[2].line_number, 4);
    }

    #[test]
    fn whole_file_failures_and_bom() {
        let nop = |b: &[u8]| {
            check(
                b,
                NumericConvention::PtBr,
                &Published::new(),
                &BTreeMap::new(),
            )
            .map(|c| c.rows.len())
        };
        assert_eq!(nop(b"codigo;descricao\nA;B\n"), Err(FileFailure::Header));
        assert_eq!(nop(HEAD.as_bytes()), Err(FileFailure::Empty));
        assert_eq!(
            nop(b"codigo;descricao;categoria;unidade;preco_unitario\nA;Caf\xe9;material;kg;1\n"),
            Err(FileFailure::Encoding)
        );
        assert_eq!(
            nop(format!("\u{feff}{HEAD}A;Item fictício;material;kg;1").as_bytes()),
            Ok(1)
        );
        assert_eq!(
            nop(format!("{HEAD}A;\"aberta;material;kg;1\n").as_bytes()),
            Err(FileFailure::Columns)
        );
        let many: String = (0..=MAX_ROWS)
            .map(|i| format!("C{i};Item fictício;material;kg;1\n"))
            .collect();
        assert_eq!(
            nop(format!("{HEAD}{many}").as_bytes()),
            Err(FileFailure::TooManyRows)
        );
    }

    #[test]
    fn unit_change_needs_registered_conversion_and_category_never_changes() {
        let mut published = Published::new();
        published.insert(
            "CIM-001".into(),
            vec![(CatalogCategory::Material, MeasureUnit::Kilogram)],
        );
        let text = format!("{HEAD}CIM-001;Cimento fictício;material;t;870\n");
        let blocked = check(
            text.as_bytes(),
            NumericConvention::PtBr,
            &published,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(blocked.errors, 1);
        assert_eq!(blocked.rows[0].previous_unit.as_deref(), Some("kg"));
        assert!(blocked.rows[0].problems[0].contains("Registre a conversão"));
        let mut conversions = BTreeMap::new();
        conversions.insert(
            "CIM-001".to_owned(),
            vec![
                UnitConversion::new(
                    MeasureUnit::Kilogram,
                    MeasureUnit::Tonne,
                    "1000".parse().unwrap(),
                )
                .unwrap(),
            ],
        );
        let ok = check(
            text.as_bytes(),
            NumericConvention::PtBr,
            &published,
            &conversions,
        )
        .unwrap();
        assert_eq!(ok.errors, 0);
        assert!(ok.rows[0].previous_unit.is_none());
        let category = check(
            format!("{HEAD}CIM-001;Cimento fictício;servico;kg;1\n").as_bytes(),
            NumericConvention::PtBr,
            &published,
            &conversions,
        )
        .unwrap();
        assert!(category.rows[0].problems[0].contains("Corrija a categoria"));
    }

    /// B2 da revisão 016: 20.000 linhas com o mesmo código não montam mensagens com todas
    /// as linhas. Cada mensagem cita poucas linhas e o total fica limitado.
    #[test]
    fn repeated_code_messages_stay_small_with_twenty_thousand_lines() {
        let many: String = (0..MAX_ROWS).map(|_| "A;xx;material;kg;1\n").collect();
        let r = run(&format!("{HEAD}{many}"), NumericConvention::PtBr);
        assert_eq!(r.rows.len(), MAX_ROWS);
        assert_eq!(r.errors, MAX_ROWS);
        let total: usize = r
            .rows
            .iter()
            .flat_map(|row| row.problems.iter())
            .map(|p| p.chars().count())
            .sum();
        let widest = r
            .rows
            .iter()
            .flat_map(|row| row.problems.iter())
            .map(|p| p.chars().count())
            .max()
            .unwrap();
        assert!(widest <= MAX_PROBLEM_CHARS, "{widest}");
        assert!(total <= MAX_ROWS * 400, "{total}");
        let repeated = r.rows[5]
            .problems
            .iter()
            .find(|p| p.contains("aparece"))
            .unwrap();
        assert!(
            repeated.contains("20.000 vezes")
                && repeated.contains("linhas 2, 3, 4 e outras 19.997"),
            "{repeated}"
        );
        for row in &r.rows {
            let sum: usize = row.problems.iter().map(|p| p.chars().count()).sum();
            assert!(sum <= MAX_ROW_PROBLEM_CHARS && row.problems.len() <= 10);
        }
    }

    /// M4 da revisão 016: a célula aparece entre aspas simples, sem escapes de depuração,
    /// e cortada; uma categoria enorme não vira um problema enorme.
    #[test]
    fn cells_in_messages_are_quoted_plainly_and_cut() {
        let huge = "x".repeat(3_000);
        let r = run(
            &format!(
                "{HEAD}A1;Item fictício;Mat\u{a0}erial;kg;1\nA2;Item fictício;{huge};kgs;1\nA3;Item fictício;material;kg;\"1,2,3\"\n"
            ),
            NumericConvention::PtBr,
        );
        let first = &r.rows[0].problems[0];
        assert!(first.starts_with("Categoria 'Mat"), "{first}");
        assert!(!first.contains("\\u") && !first.contains('"'), "{first}");
        let big = &r.rows[1].problems[0];
        assert!(big.chars().count() < 250 && big.contains("…'"), "{big}");
        assert!(r.rows[1].problems[1].starts_with("Unidade 'kgs'"));
        assert!(
            r.rows[2].problems[0].starts_with("Preço '1,2,3'"),
            "{:?}",
            r.rows[2].problems
        );
        let canonical = run(
            &format!("{HEAD}A1;Item fictício;material;kg;1e3\n"),
            NumericConvention::Canonical,
        );
        let message = &canonical.rows[0].problems[0];
        assert!(!message.contains("canônico"), "{message}");
    }

    #[test]
    fn hash_ignores_line_order_and_sees_one_digit() {
        let a = run(
            &format!("{HEAD}B;Item fictício b;material;kg;1\nA;Item fictício a;material;kg;0,85\n"),
            NumericConvention::PtBr,
        );
        let b = run(
            &format!("{HEAD}A;Item fictício a;material;kg;0,85\nB;Item fictício b;material;kg;1\n"),
            NumericConvention::PtBr,
        );
        let c = run(
            &format!(
                "{HEAD}A;Item fictício a;material;kg;0,850001\nB;Item fictício b;material;kg;1\n"
            ),
            NumericConvention::PtBr,
        );
        assert_eq!(a.hash, b.hash);
        assert_ne!(a.hash, c.hash);
    }
}
