use super::{BookSource, RenderError, Sheet};
use lopdf::{
    Document, Object, ObjectId, Stream, StringFormat,
    content::{Content, Operation},
    dictionary,
};
use std::fmt::Write as _;

mod image;

const PAGE_LINES: usize = 56;
const MAX_PDF: usize = 64 * 1024 * 1024;

struct Page {
    title: String,
    lines: Vec<Line>,
    photo: Option<usize>,
}

#[derive(Default)]
struct Line {
    text: String,
    accent: bool,
}

fn win_ansi_char(c: char) -> Option<u8> {
    Some(match c {
        ' '..='~' | '\u{a0}'..='\u{ff}' => c as u8,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201c}' => 0x93,
        '\u{201d}' => 0x94,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{2026}' => 0x85,
        '\u{20ac}' => 0x80,
        _ => return None,
    })
}

fn win_ansi(input: &str) -> Vec<u8> {
    input
        .chars()
        .map(|c| win_ansi_char(c).unwrap_or(b'?'))
        .collect()
}

fn printable(input: &str) -> String {
    // The built-in PDF font is WinAnsi. Report every unsupported scalar
    // explicitly instead of dropping a character or shortening the record.
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if matches!(c, '\n' | '\t') || win_ansi_char(c).is_some() {
            out.push(c);
        } else {
            write!(out, "[U+{:04X}]", u32::from(c)).expect("escrita em String");
        }
    }
    out
}

fn wrap(lines: &mut Vec<Line>, input: &str, accent: bool) {
    let input = printable(input);
    for line in input.lines() {
        let mut current = String::new();
        let mut width = 0;
        for word in line.split_whitespace() {
            let chars = word.chars().count();
            if width > 0 && width + chars + 1 > 93 {
                lines.push(Line {
                    text: std::mem::take(&mut current),
                    accent,
                });
                width = 0;
            }
            if width > 0 {
                current.push(' ');
                width += 1;
            }
            for c in word.chars() {
                if width == 93 {
                    lines.push(Line {
                        text: std::mem::take(&mut current),
                        accent,
                    });
                    width = 0;
                }
                current.push(c);
                width += 1;
            }
        }
        lines.push(Line {
            text: current,
            accent,
        });
    }
}

fn pages(data: &BookSource, sheets: &[Sheet]) -> Result<Vec<Page>, RenderError> {
    let mut cover = Page {
        title: "Caderno de medição".into(),
        lines: vec![],
        photo: None,
    };
    let mut plan = Vec::new();
    for sheet in sheets {
        let title = sheet.title.to_string();
        cover.lines.push(Line {
            text: format!("{} ... {}", sheet.title, plan.len() + 2),
            accent: false,
        });
        let mut lines = Vec::new();
        if sheet.rows.is_empty() {
            wrap(&mut lines, "Nenhum registro nesta seção.", false);
        }
        for (i, row) in sheet.rows.iter().enumerate() {
            if row.len() != sheet.cols.len() {
                return Err(RenderError::Snapshot);
            }
            if sheet.tab == "Capa" {
                if !row[1].raw().is_empty() {
                    wrap(
                        &mut lines,
                        &format!("{}: {}", row[0].shown(), row[1].shown()),
                        false,
                    );
                }
                continue;
            }
            let label = if sheet.tab == "Quantitativos" {
                format!("{}  |  {}  ·  {}", i + 1, row[0].shown(), row[2].shown())
            } else {
                format!("{}  |  {}", i + 1, row[0].shown())
            };
            wrap(&mut lines, &label, true);
            for (index, (header, value)) in sheet.cols.iter().zip(row).enumerate().skip(1) {
                if value.raw().is_empty() || (sheet.tab == "Quantitativos" && index == 2) {
                    continue;
                }
                wrap(&mut lines, &format!("{header}: {}", value.shown()), false);
            }
            lines.push(Line::default());
        }
        for (i, page) in lines.chunks(PAGE_LINES).enumerate() {
            let mut label = title.clone();
            if i > 0 {
                label.push_str(" (continuação)");
            }
            let lines = page
                .iter()
                .map(|l| Line {
                    text: l.text.clone(),
                    accent: l.accent,
                })
                .collect();
            plan.push(Page {
                title: label,
                lines,
                photo: None,
            });
        }
    }
    if !data.images.is_empty() {
        cover.lines.push(Line {
            text: format!("Fotografias ... {}", plan.len() + 2),
            accent: false,
        });
    }
    for (i, item) in data.images.iter().enumerate() {
        let p = &item.photo;
        let mut lines = Vec::new();
        wrap(
            &mut lines,
            &format!("Foto {} de {} · {}", i + 1, data.images.len(), p.name),
            true,
        );
        wrap(
            &mut lines,
            &format!(
                "Grupo: {} · Capturada em {} · Diário de {}",
                p.group, p.captured_on, p.diary_day
            ),
            false,
        );
        wrap(
            &mut lines,
            &format!(
                "Documento {} v{}",
                p.reference.document.id, p.reference.document.version
            ),
            false,
        );
        wrap(&mut lines, &format!("SHA-256 {}", p.sha256), false);
        if !p.in_period(data.snapshot.header.starts_on, data.snapshot.header.ends_on) {
            wrap(
                &mut lines,
                "Foto fora do período. Não supre o requisito sem exceção aprovada.",
                true,
            );
        }
        if lines.len() > 16 {
            return Err(RenderError::Limit);
        }
        plan.push(Page {
            title: "Fotografias".into(),
            lines,
            photo: Some(i),
        });
    }
    let mut intro = Vec::new();
    wrap(&mut intro, &data.organization, true);
    wrap(&mut intro, &data.snapshot.work_label, false);
    wrap(&mut intro, &data.snapshot.contract_label, false);
    wrap(
        &mut intro,
        &format!(
            "Medição {} · Revisão definitiva {} · {}",
            data.snapshot.sequence,
            data.snapshot.definitive_version,
            data.snapshot.header.purpose.label()
        ),
        false,
    );
    wrap(
        &mut intro,
        &format!("Corte deste caderno em UTC: {}", data.requested_at),
        false,
    );
    wrap(&mut intro, data.payment.label(), true);
    let cur = super::money;
    let totals = &data.snapshot.totals;
    wrap(
        &mut intro,
        &format!(
            "Período bruto: {}   ·   base: {}   ·   reajuste: {}",
            cur(totals.period).shown(),
            cur(totals.base).shown(),
            cur(totals.adjustment).shown()
        ),
        true,
    );
    intro.push(Line::default());
    wrap(&mut intro, "SUMÁRIO", true);
    intro.append(&mut cover.lines);
    cover.lines = intro;
    if cover.lines.len() > PAGE_LINES || plan.len() > 6500 {
        return Err(RenderError::Limit);
    }
    plan.insert(0, cover);
    Ok(plan)
}

fn op(name: &str, values: Vec<Object>) -> Operation {
    Operation::new(name, values)
}

fn line(ops: &mut Vec<Operation>, text: &str, size: i64, x: i64, y: i64, font: &[u8]) {
    ops.extend([
        op("BT", vec![]),
        op("Tf", vec![Object::Name(font.to_vec()), size.into()]),
        op("Td", vec![x.into(), y.into()]),
        op(
            "Tj",
            vec![Object::String(win_ansi(text), StringFormat::Literal)],
        ),
        op("ET", vec![]),
    ]);
}

pub(super) fn write(data: &BookSource, sheets: &[Sheet]) -> Result<Vec<u8>, RenderError> {
    let footer = format!(
        "Medição {} · revisão {}",
        data.snapshot.sequence, data.snapshot.definitive_version
    );
    let title = format!(
        "Caderno | Medicao {} revisao {}",
        data.snapshot.sequence, data.snapshot.definitive_version
    );
    emit(
        &pages(data, sheets)?,
        &data.images,
        "EXECUÇÃO",
        &footer,
        &title,
    )
}

/// Uma linha por registro, com o nome de cada coluna. Nada é cortado.
pub(super) fn listing(title: &str, footer: &str, sheets: &[Sheet]) -> Result<Vec<u8>, RenderError> {
    let mut lines = Vec::new();
    for sheet in sheets {
        lines.push(Line::default());
        wrap(&mut lines, sheet.title, true);
        if sheet.rows.is_empty() {
            wrap(&mut lines, "Nenhum registro.", false);
        }
        for row in &sheet.rows {
            if row.len() != sheet.cols.len() {
                return Err(RenderError::Snapshot);
            }
            let filled = sheet
                .cols
                .iter()
                .zip(row)
                .filter(|(_, cell)| !cell.raw().is_empty())
                .map(|(name, cell)| (*name, cell.shown()))
                .collect::<Vec<_>>();
            if sheet.cols.len() == 2 {
                wrap(
                    &mut lines,
                    &format!("{}: {}", row[0].shown(), row[1].shown()),
                    false,
                );
                continue;
            }
            for (i, (name, value)) in filled.iter().enumerate() {
                if i == 0 {
                    wrap(&mut lines, value, true);
                } else {
                    wrap(&mut lines, &format!("  {name}: {value}"), false);
                }
            }
        }
    }
    let plan = lines
        .chunks_mut(PAGE_LINES)
        .map(|part| Page {
            title: title.to_owned(),
            lines: part.iter_mut().map(std::mem::take).collect(),
            photo: None,
        })
        .collect::<Vec<_>>();
    if plan.len() > 6_500 {
        return Err(RenderError::Limit);
    }
    emit(
        &plan,
        &[],
        "RELATÓRIOS",
        footer,
        &canteiro_domain::reports::folded(title),
    )
}

fn emit(
    plan: &[Page],
    images: &[super::BookImage],
    area: &str,
    footer: &str,
    name: &str,
) -> Result<Vec<u8>, RenderError> {
    let mut pdf = Document::with_version("1.4");
    pdf.reference_table.cross_reference_type = lopdf::xref::XrefType::CrossReferenceTable;
    let pages_id = pdf.new_object_id();
    let code=pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Courier","Encoding"=>"WinAnsiEncoding"});
    let heading=pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold","Encoding"=>"WinAnsiEncoding"});
    let mono_bold=pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Courier-Bold","Encoding"=>"WinAnsiEncoding"});
    let fonts = dictionary! {"F1"=>code,"F2"=>heading,"F3"=>mono_bold};
    let mut ids = Vec::with_capacity(plan.len());
    let mut embedded_bytes = 0usize;
    let mut decompression_budget = 768 * 1024 * 1024;
    for (i, page) in plan.iter().enumerate() {
        let mut ops = vec![
            op(
                "rg",
                vec![0.08_f32.into(), 0.19_f32.into(), 0.32_f32.into()],
            ),
            op("re", vec![0.into(), 773.into(), 595.into(), 69.into()]),
            op("f", vec![]),
            op("g", vec![1.into()]),
        ];
        line(
            &mut ops,
            &format!("CANTEIRO 360  /  {area}"),
            11,
            36,
            811,
            b"F3",
        );
        line(&mut ops, &page.title, 18, 36, 786, b"F2");
        ops.push(op(
            "rg",
            vec![0.12_f32.into(), 0.17_f32.into(), 0.23_f32.into()],
        ));
        for (j, row) in page.lines.iter().enumerate() {
            line(
                &mut ops,
                &row.text,
                9,
                36,
                751 - j as i64 * 12,
                if row.accent { b"F3" } else { b"F1" },
            );
        }
        line(
            &mut ops,
            &format!(
                "{footer}                          Página {} / {}",
                i + 1,
                plan.len()
            ),
            9,
            36,
            36,
            b"F1",
        );
        let mut resources = dictionary! {"Font"=>fonts.clone()};
        if let Some(index) = page.photo {
            let visual = image::prepare(&images[index], &mut decompression_budget)?;
            embedded_bytes = embedded_bytes
                .checked_add(visual.stream.content.len())
                .ok_or(RenderError::Limit)?;
            if embedded_bytes > MAX_PDF - 2 * 1024 * 1024 {
                return Err(RenderError::Limit);
            }
            let picture_id = pdf.add_object(visual.stream);
            let (best_w, best_h) = (523i64, 500i64);
            let (w, h) = (i64::from(visual.width), i64::from(visual.height));
            let (sw, sh) = if w * best_h >= h * best_w {
                (best_w, (h * best_w / w).max(1))
            } else {
                ((w * best_h / h).max(1), best_h)
            };
            let (x, y) = ((595 - sw) / 2, 67 + (best_h - sh) / 2);
            resources.set("XObject", dictionary! {"Foto"=>picture_id});
            ops.extend([
                op("q", vec![]),
                op(
                    "cm",
                    vec![sw.into(), 0.into(), 0.into(), sh.into(), x.into(), y.into()],
                ),
                op("Do", vec![Object::Name(b"Foto".to_vec())]),
                op("Q", vec![]),
            ]);
        }
        let stream = Content { operations: ops }
            .encode()
            .map_err(|_| RenderError::Render)?;
        let content = pdf.add_object(Stream::new(dictionary! {}, stream));
        let id=pdf.add_object(dictionary! {"Type"=>"Page","Parent"=>pages_id,"Resources"=>resources,"Contents"=>content});
        ids.push(id);
    }
    pdf.objects.insert(
        pages_id,
        dictionary! {
            "Type"=>"Pages","Kids"=>ids.iter().copied().map(Object::Reference).collect::<Vec<_>>(),
            "Count"=>ids.len() as i64,"MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()]
        }
        .into(),
    );
    let root: ObjectId = pdf.add_object(
        dictionary! {"Type"=>"Catalog","Pages"=>pages_id,"Lang"=>Object::string_literal("pt-BR")},
    );
    let info = pdf.add_object(dictionary! {"Title"=>Object::string_literal(name)});
    pdf.trailer.set("Root", root);
    pdf.trailer.set("Info", info);
    pdf.compress();
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).map_err(|_| RenderError::Render)?;
    if bytes.len() > MAX_PDF {
        return Err(RenderError::Limit);
    }
    Ok(bytes)
}
