use super::{Cell, RenderError, Sheet};
use canteiro_domain::budget_xlsx::store_worksheet_parts;
use std::fmt::Write as _;

const LIMIT: usize = 48 * 1024 * 1024;
const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><color rgb="FFFFFFFF"/><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF163250"/><bgColor indexed="64"/></patternFill></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="2" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;

fn escape(out: &mut String, input: &str) -> Result<(), RenderError> {
    if input.chars().count() > 32767 {
        return Err(RenderError::Limit);
    }
    for (offset, ch) in input.char_indices() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            '\u{fffe}' | '\u{ffff}' | '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' => {
                return Err(RenderError::Snapshot);
            }
            '_' if input
                .as_bytes()
                .get(offset + 1..offset + 7)
                .is_some_and(|v| {
                    v[0] == b'x' && v[1..5].iter().all(u8::is_ascii_hexdigit) && v[5] == b'_'
                }) =>
            {
                out.push_str("_x005F_")
            }
            _ => out.push(ch),
        }
    }
    Ok(())
}

fn can_be_number(value: &str) -> bool {
    // Excel cannot faithfully display decimal values with more than 15
    // significant digits. Store only these outliers as original decimal text.
    let digits: String = value
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(char::from)
        .collect();
    !digits.is_empty()
        && digits.trim_start_matches('0').trim_end_matches('0').len() <= 15
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}

fn row(out: &mut String, index: usize, cells: &[Cell]) -> Result<(), RenderError> {
    if cells.len() > 26 || index > 1_048_576 {
        return Err(RenderError::Limit);
    }
    write!(out, "<row r=\"{index}\">").map_err(|_| RenderError::Render)?;
    for (offset, cell) in cells.iter().enumerate() {
        let value = cell.raw();
        if value.is_empty() {
            continue;
        }
        let column = char::from(b'A' + offset as u8);
        match cell {
            Cell::Number(value, is_money) if can_be_number(value) => {
                let style = usize::from(*is_money);
                write!(
                    out,
                    "<c r=\"{column}{index}\" s=\"{style}\" t=\"n\"><v>{value}</v></c>"
                )
                .map_err(|_| RenderError::Render)?;
            }
            _ => {
                let style = if index == 1 { 2 } else { 0 };
                write!(out, "<c r=\"{column}{index}\" s=\"{style}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">").map_err(|_| RenderError::Render)?;
                escape(out, value)?;
                out.push_str("</t></is></c>");
            }
        }
    }
    out.push_str("</row>");
    if out.len() > LIMIT {
        return Err(RenderError::Limit);
    }
    Ok(())
}

pub(super) fn write(sheets: &[Sheet]) -> Result<Vec<u8>, RenderError> {
    let mut types = format!(
        "{XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>"
    );
    let root = format!(
        "{XML}<Relationships xmlns=\"{PACKAGE}\"><Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
    );
    let mut workbook = format!(
        "{XML}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\"><bookViews><workbookView/></bookViews><sheets>"
    );
    let mut relations = format!(
        "{XML}<Relationships xmlns=\"{PACKAGE}\"><Relationship Id=\"rIdStyles\" Type=\"{OFFICE}/styles\" Target=\"styles.xml\"/>"
    );
    let mut parts = Vec::new();
    for (offset, sheet) in sheets.iter().enumerate() {
        let index = offset + 1;
        write!(types,"<Override PartName=\"/xl/worksheets/sheet{index}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>").map_err(|_|RenderError::Render)?;
        write!(
            workbook,
            "<sheet name=\"{}\" sheetId=\"{index}\" r:id=\"rId{index}\"/>",
            sheet.tab
        )
        .map_err(|_| RenderError::Render)?;
        write!(relations,"<Relationship Id=\"rId{index}\" Type=\"{OFFICE}/worksheet\" Target=\"worksheets/sheet{index}.xml\"/>").map_err(|_|RenderError::Render)?;
        let mut out = format!(
            "{XML}<worksheet xmlns=\"{MAIN}\"><sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews><cols>"
        );
        for (i, label) in sheet.cols.iter().enumerate() {
            let column = i + 1;
            let width = if index == 1 {
                if i == 0 { 46 } else { 76 }
            } else {
                label.chars().count().clamp(17, 35) + 2
            };
            write!(
                out,
                "<col min=\"{column}\" max=\"{column}\" width=\"{width}\" customWidth=\"1\"/>"
            )
            .map_err(|_| RenderError::Render)?;
        }
        out.push_str("</cols><sheetData>");
        let header = sheet
            .cols
            .iter()
            .map(|v| Cell::Text((*v).into()))
            .collect::<Vec<_>>();
        row(&mut out, 1, &header)?;
        for (i, values) in sheet.rows.iter().enumerate() {
            if values.len() != header.len() {
                return Err(RenderError::Snapshot);
            }
            row(&mut out, i + 2, values)?;
        }
        out.push_str("</sheetData>");
        if index > 1 && !sheet.rows.is_empty() {
            let last = char::from(b'A' + (sheet.cols.len() - 1) as u8);
            write!(
                out,
                "<autoFilter ref=\"A1:{last}{}\"/>",
                sheet.rows.len() + 1
            )
            .map_err(|_| RenderError::Render)?;
        }
        out.push_str("</worksheet>");
        parts.push((format!("xl/worksheets/sheet{index}.xml"), out));
    }
    types.push_str("</Types>");
    workbook.push_str("</sheets></workbook>");
    relations.push_str("</Relationships>");
    let mut entries = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", relations.as_bytes()),
        ("xl/styles.xml", STYLES.as_bytes()),
    ];
    entries.extend(
        parts
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_bytes())),
    );
    let len = entries.iter().map(|(_, v)| v.len()).sum::<usize>();
    if len > LIMIT - 8192 {
        return Err(RenderError::Limit);
    }
    store_worksheet_parts(&entries).ok_or(RenderError::Render)
}
