//! Issue 19: importação e exportação da planilha orçamentária com base isolada e papéis
//! reais. Critérios: `1.234,56` vira `1234.56`; uma linha inválida impede a importação
//! inteira e mostra a célula e a causa; fórmula, macro e conteúdo executável não são
//! executados; exportar e reimportar conserva hierarquia, unidades, quantidades, preços e
//! totais em 10.000 serviços. Negativos: empresa errada, acesso direto pelo lote de
//! outra pessoa, versão antiga, mesma chave com outro conteúdo, corrida pela mesma
//! confirmação, reserva vencida e vínculo perdido.
use super::*;
use crate::auth::organizations::BudgetSheetWorker;
use canteiro_contracts::forms::format_decimal_pt_br;
use canteiro_domain::decimal::ExactDecimal;
use canteiro_persistence::budget_sheets::BudgetSheetJobs;
use std::io::Write as _;

fn dec(v: &str) -> ExactDecimal {
    ExactDecimal::from_str(v).unwrap()
}

const HEADER: &str =
    "Item;Nível;Código;Descrição;Unidade;Quantidade;Preço unitário (R$);Grupo de serviço";

fn csv(lines: &[String]) -> Vec<u8> {
    let mut out = format!("{HEADER}\n");
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
    out.into_bytes()
}

/// Grupo 1, etapa 1.1 e `n` serviços 1.1.k com valores exatos em pt-BR; o serviço
/// `bad` (se houver) recebe a unidade `mt`, que não existe.
fn services(n: usize, bad: Option<usize>) -> Vec<String> {
    let mut out = vec![
        "1;Grupo;;Fundações fictícias;;;;SG-01".to_owned(),
        "1.1;Etapa;;Estacas fictícias;;;;".to_owned(),
    ];
    for k in 1..=n {
        let unit = if Some(k) == bad { "mt" } else { "m²" };
        let q = if k == 1 {
            "1.234,56".to_owned()
        } else {
            format!("{},5", k % 97 + 1)
        };
        out.push(format!(
            "1.1.{k};Serviço;S-{k:04};Serviço fictício {k};{unit};{q};{},35;",
            k % 50 + 1
        ));
    }
    out
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn by_import(budget: &str, import: &str) -> BudgetQuery {
    BudgetQuery {
        budget: Some(budget.into()),
        import: Some(import.into()),
        ..BudgetQuery::default()
    }
}

impl Fixture {
    async fn import_step(
        &self,
        p: &Person,
        budget: &str,
        lease: &str,
        step: ImportStep,
    ) -> Result<BudgetsResponse, AuthError> {
        let rev = self.revision(p, budget).await;
        self.import_at(p, &rev.id, rev.version, lease, step).await
    }
    async fn import_at(
        &self,
        p: &Person,
        revision: &str,
        version: i64,
        lease: &str,
        step: ImportStep,
    ) -> Result<BudgetsResponse, AuthError> {
        let context = self.bctx(p).await;
        self.bx(
            p,
            BudgetCommand::Import {
                context,
                revision_id: revision.into(),
                lease_id: lease.into(),
                expected_version: version,
                step,
            },
        )
        .await
    }
    async fn upload(
        &self,
        p: &Person,
        budget: &str,
        lease: &str,
        name: &str,
        bytes: &[u8],
    ) -> String {
        self.import_step(
            p,
            budget,
            lease,
            ImportStep::Upload {
                file_name: name.into(),
                numeric_convention: "pt_br".into(),
                content_base64: b64(bytes),
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn read_queue(&self) -> crate::auth::organizations::SheetReadSummary {
        BudgetSheetWorker::new(BudgetSheetJobs::new(self.database.clone()))
            .run_once(20)
            .await
            .unwrap()
    }
    async fn sheet_preview(&self, p: &Person, budget: &str, import: &str) -> ImportPreview {
        self.bstate(p, &by_import(budget, import))
            .await
            .unwrap()
            .budget
            .unwrap()
            .revision
            .unwrap()
            .import
            .unwrap()
    }
    async fn sheet_confirm(
        &self,
        p: &Person,
        budget: &str,
        lease: &str,
        preview: &ImportPreview,
    ) -> Result<BudgetsResponse, AuthError> {
        let rev = self.revision(p, budget).await;
        self.import_at(
            p,
            &rev.id,
            preview.version,
            lease,
            ImportStep::Confirm {
                import_id: preview.id.clone(),
                preview_hash: preview.preview_hash.clone(),
            },
        )
        .await
    }
    async fn items(&self, revision: &str) -> i64 {
        self.bcount(&format!("SELECT count(*) FROM canteiro.budget_items WHERE revision_id='{revision}' AND removed_at IS NULL")).await
    }
}

/// XLSX mínimo, montado à mão, com as células dadas na aba e partes extras.
fn xlsx(sheet: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#.to_vec()),
        ("xl/workbook.xml", br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Planilha1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec()),
        ("xl/_rels/workbook.xml.rels", br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec()),
        ("xl/worksheets/sheet1.xml", format!(r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet}</sheetData></worksheet>"#).into_bytes()),
    ];
    for (n, d) in parts
        .iter()
        .map(|(n, d)| (*n, d.as_slice()))
        .chain(extra.iter().copied())
    {
        z.start_file(n, o).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn inline(r: u32, values: &[&str]) -> String {
    let cells: String = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                r#"<c r="{}{r}" t="inlineStr"><is><t>{v}</t></is></c>"#,
                (b'A' + i as u8) as char
            )
        })
        .collect();
    format!(r#"<row r="{r}">{cells}</row>"#)
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn budget_sheet_import_is_previewed_atomic_and_resent_without_duplicates() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp1").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    // 999 serviços válidos e um com unidade inválida: zero linhas importadas.
    let bad = csv(&services(1000, Some(1000)));
    let id = f
        .upload(&s.editor, &budget, &lease, "orcamento-ficticio.csv", &bad)
        .await;
    let queued = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!(queued.status, "queued");
    assert!(queued.message.contains("pode sair"));
    // Mesmo arquivo de novo enquanto o lote está aberto: o mesmo lote, sem duplicar.
    assert_eq!(
        f.upload(&s.editor, &budget, &lease, "orcamento-ficticio.csv", &bad)
            .await,
        id
    );
    assert_eq!(f.read_queue().await.ready, 1);
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!((p.rows, p.inserts, p.rejected), (1002, 1001, 1));
    assert!(!p.can_confirm);
    assert!(p.effect.starts_with("Nada será importado"), "{}", p.effect);
    let wrong = &p.lines[0];
    assert_eq!(wrong.action, "rejected");
    assert_eq!(wrong.line, 1003);
    assert!(
        wrong.issues[0].starts_with("E1003 (Unidade): a unidade \"mt\" não está cadastrada"),
        "{:?}",
        wrong.issues
    );
    let refused = f.sheet_confirm(&s.editor, &budget, &lease, &p).await;
    error(refused, "import_rejected_rows");
    assert_eq!(f.items(&rev.id).await, 0, "nenhuma linha importada");
    // Excluir a linha explicitamente libera a importação; a prévia antiga não vale.
    f.import_step(
        &s.editor,
        &budget,
        &lease,
        ImportStep::Exclude {
            import_id: id.clone(),
            lines: vec![1003],
            excluded: true,
        },
    )
    .await
    .unwrap();
    error(
        f.sheet_confirm(&s.editor, &budget, &lease, &p).await,
        "import_preview_changed",
    );
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!((p.inserts, p.rejected, p.excluded), (1001, 0, 1));
    assert!(p.can_confirm, "{}", p.blocked_reason);
    let done = f
        .sheet_confirm(&s.editor, &budget, &lease, &p)
        .await
        .unwrap();
    assert!(done.message.contains("de uma vez"), "{}", done.message);
    assert_eq!(f.items(&rev.id).await, 999);
    // 1.234,56 preserva 1234.56; total da linha truncado em 2 casas.
    let q: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT quantity::text||'|'||line_total::text FROM canteiro.budget_items WHERE revision_id='{}' AND code='S-0001'", rev.id)))
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(q, "1234.56|2901.21");
    // Total independente: soma de trunc(q × pu, 2) em decimal exato.
    let expected = (1..=999_usize).fold(ExactDecimal::ZERO, |acc, k| {
        let q = if k == 1 {
            dec("1234.56")
        } else {
            dec(&format!("{}.5", k % 97 + 1))
        };
        let p = dec(&format!("{}.35", k % 50 + 1));
        acc.checked_add(q.checked_mul(p).unwrap().truncate(2).unwrap())
            .unwrap()
    });
    let after = f.revision(&s.editor, &budget).await;
    assert_eq!(
        after.total,
        format!(
            "R$ {}",
            format_decimal_pt_br(&expected.fixed_text(2).unwrap())
        )
    );
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.budget_operations WHERE revision_id='{}' AND kind='import'", rev.id)).await, 1);
    // Revisão 020, N4: o resumo do lote importado vem da auditoria. Um resumo forjado no
    // lote (fora das regras) não aparece na tela.
    let shown = f.sheet_preview(&s.editor, &budget, &id).await;
    assert!(
        shown.message.contains("999 serviços incluídos"),
        "{}",
        shown.message
    );
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.budget_sheet_imports SET applied_summary=jsonb_set(jsonb_set(applied_summary,'{servicos_incluidos}','1000'),'{total_antes}','\"9999999.00\"') WHERE id=$1")
        .bind(Uuid::parse_str(&id).unwrap())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let forged = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!(forged.message, shown.message);
    assert!(
        !forged.message.contains("1000 serviços") && !forged.message.contains("9.999.999"),
        "{}",
        forged.message
    );
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}' AND action='budget_sheet_imported'")).await, 1);
    // O nome do arquivo (que pode trazer dado pessoal) não vai para a auditoria.
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}' AND action LIKE 'budget_sheet%' AND (coalesce(before::text,'')||coalesce(after::text,'') LIKE '%orcamento-ficticio%' OR reason LIKE '%orcamento-ficticio%')")).await,
        0
    );
    assert!(f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}' AND action='budget_sheet_import_queued'")).await >= 1);
    // No histórico, os atos aparecem com rótulos legíveis, sem identificadores internos.
    let history = f
        .service
        .history_context(&s.editor.token, None, false)
        .await
        .unwrap();
    let sheet_events: Vec<_> = history
        .state
        .events
        .iter()
        .filter(|e| e.action.starts_with("budget_sheet"))
        .collect();
    assert!(
        sheet_events
            .iter()
            .any(|e| e.action_label == "Planilha importada")
    );
    assert!(
        sheet_events
            .iter()
            .any(|e| e.action_label == "Planilha enviada para importação")
    );
    for e in &sheet_events {
        assert_ne!(e.entity_label, "Registro", "{e:?}");
        for c in &e.changes {
            assert!(
                Uuid::parse_str(&c.after).is_err() && Uuid::parse_str(&c.before).is_err(),
                "{e:?}"
            );
            assert!(!c.label.contains('_'), "{e:?}");
        }
    }
    // A importação não é desfeita pelo Desfazer.
    assert!(after.undo.is_none());
    // Lote aplicado não é aplicado de novo.
    error(
        f.sheet_confirm(&s.editor, &budget, &lease, &p).await,
        "import_decided",
    );
    // Corrigir e reenviar: só a linha corrigida entra; as outras ficam sem mudança.
    let fixed = csv(&services(1000, None));
    let id2 = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "orcamento-corrigido.csv",
            &fixed,
        )
        .await;
    assert_ne!(id2, id);
    f.read_queue().await;
    let p2 = f.sheet_preview(&s.editor, &budget, &id2).await;
    assert_eq!(
        (p2.inserts, p2.updates, p2.unchanged, p2.rejected),
        (1, 0, 1001, 0),
        "{:?}",
        p2.lines.first()
    );
    f.sheet_confirm(&s.editor, &budget, &lease, &p2)
        .await
        .unwrap();
    assert_eq!(f.items(&rev.id).await, 1000);
    // O mesmo arquivo pela terceira vez: nada a importar, nada duplicado.
    let id3 = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "orcamento-corrigido.csv",
            &fixed,
        )
        .await;
    f.read_queue().await;
    let p3 = f.sheet_preview(&s.editor, &budget, &id3).await;
    assert_eq!((p3.inserts, p3.updates), (0, 0));
    assert!(!p3.can_confirm && p3.blocked_reason.contains("Nada a importar"));
    error(
        f.sheet_confirm(&s.editor, &budget, &lease, &p3).await,
        "invalid_input",
    );
    // Alterar preço de um serviço existente aparece como alteração com antes e depois.
    let mut changed = services(1000, None);
    changed[3] = "1.1.2;Serviço;S-0002;Serviço fictício 2;m²;3,5;99,99;".into();
    f.import_step(
        &s.editor,
        &budget,
        &lease,
        ImportStep::Discard { import_id: id3 },
    )
    .await
    .unwrap();
    let id4 = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "orcamento-preco.csv",
            &csv(&changed),
        )
        .await;
    f.read_queue().await;
    let p4 = f.sheet_preview(&s.editor, &budget, &id4).await;
    assert_eq!((p4.inserts, p4.updates), (0, 1));
    let line = p4.lines.iter().find(|l| l.action == "update").unwrap();
    assert_eq!(
        line.changes,
        vec!["Preço unitário: 3,35 → 99,99".to_owned()]
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn budget_sheet_files_never_run_formulas_or_macros() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp2").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    // Recusados já no envio: extensão de macro, XLS antigo (OLE) e arquivo que não é planilha.
    for (name, bytes) in [
        ("orcamento.xlsm", b"PK\x03\x04".to_vec()),
        (
            "orcamento.xls",
            vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0],
        ),
        ("orcamento.exe", b"MZ".to_vec()),
    ] {
        let r = f
            .import_step(
                &s.editor,
                &budget,
                &lease,
                ImportStep::Upload {
                    file_name: name.into(),
                    numeric_convention: "pt_br".into(),
                    content_base64: b64(&bytes),
                },
            )
            .await;
        error(r, "invalid_input");
    }
    // Macro escondida num .xlsx: recusada na leitura, com o motivo.
    let macro_file = xlsx(&inline(1, &["Item"]), &[("xl/vbaProject.bin", b"x")]);
    let m = f
        .upload(&s.editor, &budget, &lease, "com-macro.xlsx", &macro_file)
        .await;
    // Fórmulas: valor guardado com aviso; vínculo externo e fórmula sem valor rejeitados;
    // texto que parece fórmula fica como texto.
    let sheet = [
        inline(1, &["Item", "Nível", "Código", "Descrição", "Unidade", "Quantidade", "Preço unitário", "Grupo de serviço"]),
        inline(2, &["1", "Grupo", "", "Grupo fictício", "", "", "", "SG-01"]),
        inline(3, &["1.1", "Etapa", "", "Etapa fictícia"]),
        r#"<row r="4"><c r="A4" t="inlineStr"><is><t>1.1.1</t></is></c><c r="B4" t="inlineStr"><is><t>Serviço</t></is></c><c r="C4" t="inlineStr"><is><t>F-1</t></is></c><c r="D4" t="inlineStr"><is><t>=HYPERLINK("http://exemplo.invalid","x")</t></is></c><c r="E4" t="inlineStr"><is><t>m</t></is></c><c r="F4"><f>2*3</f><v>6</v></c><c r="G4"><v>10</v></c></row>"#.to_owned(),
        r#"<row r="5"><c r="A5" t="inlineStr"><is><t>1.1.2</t></is></c><c r="B5" t="inlineStr"><is><t>Serviço</t></is></c><c r="C5" t="inlineStr"><is><t>F-2</t></is></c><c r="D5" t="inlineStr"><is><t>Vínculo externo</t></is></c><c r="E5" t="inlineStr"><is><t>m</t></is></c><c r="F5"><v>1</v></c><c r="G5"><f>[1]Plan1!A1</f><v>99</v></c></row>"#.to_owned(),
    ]
    .concat();
    let formulas = xlsx(&sheet, &[]);
    let fid = f
        .upload(&s.editor, &budget, &lease, "formulas.xlsx", &formulas)
        .await;
    // Revisão 019, M2: no arquivo que tem vínculos com outros arquivos, nenhuma fórmula é
    // aceita, nem a que não cita outro arquivo (o vínculo pode vir por nome definido).
    let first_rows: String = sheet.split("<row r=\"5\"").next().unwrap().to_owned();
    let linked = xlsx(
        &first_rows,
        &[("xl/externalLinks/externalLink1.xml", b"<externalLink/>")],
    );
    let lid = f
        .upload(&s.editor, &budget, &lease, "com-vinculos.xlsx", &linked)
        .await;
    let read = f.read_queue().await;
    assert_eq!((read.ready, read.failed), (2, 1));
    let lp = f.sheet_preview(&s.editor, &budget, &lid).await;
    let l4 = lp.lines.iter().find(|l| l.line == 4).unwrap();
    assert_eq!(l4.action, "rejected");
    assert!(
        l4.issues
            .iter()
            .any(|i| i.starts_with("F4") && i.contains("vínculos com outros arquivos")),
        "{:?}",
        l4.issues
    );
    f.import_step(
        &s.editor,
        &budget,
        &lease,
        ImportStep::Discard { import_id: lid },
    )
    .await
    .unwrap();
    let mp = f.sheet_preview(&s.editor, &budget, &m).await;
    assert_eq!(mp.status, "failed");
    assert!(mp.message.contains("macro"), "{}", mp.message);
    let fp = f.sheet_preview(&s.editor, &budget, &fid).await;
    let l4 = fp.lines.iter().find(|l| l.line == 4).unwrap();
    let l5 = fp.lines.iter().find(|l| l.line == 5).unwrap();
    assert_eq!(l4.action, "insert");
    assert!(l4.text.contains("=HYPERLINK"), "texto literal: {}", l4.text);
    assert!(
        l4.warnings
            .iter()
            .any(|w| w.starts_with("F4") && w.contains("não foi executada"))
    );
    assert_eq!(l5.action, "rejected");
    assert!(
        l5.issues
            .iter()
            .any(|i| i.starts_with("G5") && i.contains("outro arquivo"))
    );
    assert!(!fp.can_confirm);
    // Excluir a linha 5 e importar: a linha 4 entra com a quantidade guardada (6).
    f.import_step(
        &s.editor,
        &budget,
        &lease,
        ImportStep::Exclude {
            import_id: fid.clone(),
            lines: vec![5],
            excluded: true,
        },
    )
    .await
    .unwrap();
    let fp = f.sheet_preview(&s.editor, &budget, &fid).await;
    f.sheet_confirm(&s.editor, &budget, &lease, &fp)
        .await
        .unwrap();
    let stored: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT description||'|'||quantity::text FROM canteiro.budget_items WHERE revision_id='{}' AND code='F-1'", rev.id)))
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(stored, "=HYPERLINK(\"http://exemplo.invalid\",\"x\")|6");
    // A exportação CSV neutraliza o texto que parece fórmula e o XLSX não tem fórmula.
    let csv_file = f
        .service
        .budget_sheet_export(&s.editor.token, &budget, &rev.id, "csv", "pt_br")
        .await
        .unwrap();
    let text = String::from_utf8(csv_file.bytes).unwrap();
    assert!(text.contains(";\"'=HYPERLINK("), "{text}");
    let x = f
        .service
        .budget_sheet_export(&s.viewer.token, &budget, &rev.id, "xlsx", "pt_br")
        .await
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(x.bytes)).unwrap();
    for i in 0..archive.len() {
        let mut part = String::new();
        std::io::Read::read_to_string(&mut archive.by_index(i).unwrap(), &mut part).unwrap();
        assert!(
            !part.contains("<f>") && !part.contains("<f "),
            "sem fórmula no arquivo"
        );
    }
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn budget_sheet_import_access_version_key_race_and_lost_link_are_enforced() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp3").await;
    let other = f.budget_shop("imp4").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    let id = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "lote.csv",
            &csv(&services(20, None)),
        )
        .await;
    f.read_queue().await;
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    // Consulta não importa nem vê o lote; o administrador também não vê o lote de outra
    // pessoa; outra empresa recebe a mesma resposta de inexistente.
    error(
        f.import_at(
            &s.viewer,
            &rev.id,
            rev.version,
            "",
            ImportStep::Discard {
                import_id: id.clone(),
            },
        )
        .await,
        "budget_forbidden",
    );
    assert!(
        f.bstate(&s.admin, &by_import(&budget, &id))
            .await
            .unwrap()
            .budget
            .unwrap()
            .revision
            .unwrap()
            .import
            .is_none()
    );
    error(
        f.import_at(
            &other.admin,
            &rev.id,
            rev.version,
            "",
            ImportStep::Discard {
                import_id: id.clone(),
            },
        )
        .await,
        "budget_unavailable",
    );
    error(
        f.service
            .budget_sheet_export(&other.admin.token, &budget, &rev.id, "xlsx", "pt_br")
            .await,
        "budget_unavailable",
    );
    error(
        f.service
            .budget_sheet_export(&s.contract_only.token, &budget, &rev.id, "csv", "pt_br")
            .await,
        "budget_unavailable",
    );
    // Versão antiga: outra alteração depois da prévia recusa a confirmação.
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Outro grupo".into(),
            service_group_id: Some(s.group.clone()),
        },
    )
    .await
    .unwrap();
    error(
        f.sheet_confirm(&s.editor, &budget, &lease, &p).await,
        "version_conflict",
    );
    // Mesma chave com outro conteúdo.
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    let key = Uuid::new_v4();
    let context = f.bctx(&s.editor).await;
    let excl = |lines: Vec<u32>| BudgetCommand::Import {
        context: context.clone(),
        revision_id: rev.id.clone(),
        lease_id: lease.clone(),
        expected_version: p.version,
        step: ImportStep::Exclude {
            import_id: id.clone(),
            lines,
            excluded: true,
        },
    };
    f.service
        .budgets_execute(&s.editor.token, excl(vec![22]), Some(key), &none())
        .await
        .unwrap();
    let again = f
        .service
        .budgets_execute(&s.editor.token, excl(vec![22]), Some(key), &none())
        .await
        .unwrap();
    assert!(again.replayed);
    error(
        f.service
            .budgets_execute(&s.editor.token, excl(vec![21]), Some(key), &none())
            .await,
        "operation_key_reused",
    );
    f.import_step(
        &s.editor,
        &budget,
        &lease,
        ImportStep::Exclude {
            import_id: id.clone(),
            lines: vec![22],
            excluded: false,
        },
    )
    .await
    .unwrap();
    // Corrida: duas confirmações da mesma prévia ao mesmo tempo gravam uma vez só.
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert!(p.can_confirm, "{}", p.blocked_reason);
    let (a, b) = tokio::join!(
        f.sheet_confirm(&s.editor, &budget, &lease, &p),
        f.sheet_confirm(&s.editor, &budget, &lease, &p)
    );
    assert_eq!(
        [a.is_ok(), b.is_ok()].iter().filter(|x| **x).count(),
        1,
        "{:?} {:?}",
        a.as_ref().err().map(|e| e.code()),
        b.as_ref().err().map(|e| e.code())
    );
    assert_eq!(f.items(&rev.id).await, 20);
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.budget_operations WHERE revision_id='{}' AND kind='import'", rev.id)).await, 1);
    // Reserva vencida: enviar e confirmar pedem nova reserva.
    let id2 = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "lote-2.csv",
            &csv(&services(21, None)),
        )
        .await;
    f.read_queue().await;
    let p2 = f.sheet_preview(&s.editor, &budget, &id2).await;
    let mut admin_tx = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *admin_tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.edit_allocations SET acquired_at=clock_timestamp()-interval '10 minutes',renewed_at=clock_timestamp()-interval '10 minutes',expires_at=clock_timestamp()-interval '5 minutes' WHERE entity_id=$1")
        .bind(Uuid::parse_str(&rev.id).unwrap()).execute(&mut *admin_tx).await.unwrap();
    admin_tx.commit().await.unwrap();
    error(
        f.sheet_confirm(&s.editor, &budget, &lease, &p2).await,
        "edit_lost",
    );
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    // Gestor inativado (vínculo perdido no orçamento): nem confirma nem vê o lote.
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::InactivateManager {
            context,
            budget_id: budget.clone(),
            user_id: s.editor.id.to_string(),
            reason: "Troca de equipe fictícia".into(),
        },
    )
    .await
    .unwrap();
    error(
        f.sheet_confirm(&s.editor, &budget, &lease, &p2).await,
        "budget_forbidden",
    );
    assert!(
        f.bstate(&s.editor, &by_import(&budget, &id2))
            .await
            .unwrap()
            .budget
            .unwrap()
            .revision
            .unwrap()
            .import
            .is_none()
    );
    assert_eq!(f.items(&rev.id).await, 20);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn ten_thousand_services_exported_and_reimported_keep_hierarchy_values_and_totals() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp5").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    // 10.000 serviços em 5 grupos, 20 etapas por grupo e 2 subetapas por etapa.
    let mut lines = vec![];
    let mut k = 0;
    for g in 1..=5 {
        lines.push(format!("{g};Grupo;;Grupo fictício {g};;;;SG-01"));
        for e in 1..=20 {
            lines.push(format!("{g}.{e};Etapa;;Etapa fictícia {g}.{e};;;;"));
            for sub in 1..=2 {
                lines.push(format!(
                    "{g}.{e}.{sub};Subetapa;;Subetapa fictícia {g}.{e}.{sub};;;;"
                ));
                for i in 1..=50 {
                    k += 1;
                    let unit = ["m", "m²", "m³", "kg", "un", "h"][k % 6];
                    lines.push(format!("{g}.{e}.{sub}.{i};Serviço;C-{k:05};Serviço fictício {k};{unit};{},{:06};{},{:04}", k % 900 + 1, k * 7 % 1_000_000, k % 3000, k % 10_000));
                }
            }
        }
    }
    assert_eq!(k, 10_000);
    let started = std::time::Instant::now();
    let id = f
        .upload(&s.editor, &budget, &lease, "dez-mil.csv", &csv(&lines))
        .await;
    f.read_queue().await;
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!(
        (p.inserts, p.rejected),
        (10_000 + 5 + 100 + 200, 0),
        "{:?}",
        p.lines.first()
    );
    f.sheet_confirm(&s.editor, &budget, &lease, &p)
        .await
        .unwrap();
    let elapsed = started.elapsed();
    let first = f.revision(&s.editor, &budget).await;
    assert_eq!(f.items(&rev.id).await, 10_000);
    // Exportar em XLSX e CSV e reimportar na mesma revisão: nada muda.
    for (format, conv) in [("xlsx", "pt_br"), ("csv", "pt_br"), ("csv", "canonical")] {
        let file = f
            .service
            .budget_sheet_export(&s.editor.token, &budget, &rev.id, format, conv)
            .await
            .unwrap();
        assert!(file.file_name.ends_with(&format!(".{format}")));
        let id = f
            .import_step(
                &s.editor,
                &budget,
                &lease,
                ImportStep::Upload {
                    file_name: file.file_name.clone(),
                    numeric_convention: conv.into(),
                    content_base64: b64(&file.bytes),
                },
            )
            .await
            .unwrap()
            .subject
            .unwrap();
        f.read_queue().await;
        let again = f.sheet_preview(&s.editor, &budget, &id).await;
        assert_eq!(
            (again.inserts, again.updates, again.rejected, again.absent),
            (0, 0, 0, 0),
            "{format}/{conv}: {:?}",
            again.lines.first()
        );
        assert_eq!(again.unchanged, 10_305);
        f.import_step(
            &s.editor,
            &budget,
            &lease,
            ImportStep::Discard { import_id: id },
        )
        .await
        .unwrap();
    }
    // Reimportar o XLSX noutra variação (revisão vazia): a mesma estrutura e os mesmos
    // valores, linha a linha, e o mesmo total.
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::CreateVariation {
            context,
            budget_id: budget.clone(),
            work_id: s.other_work.clone(),
            name: "Bloco B".into(),
        },
    )
    .await
    .unwrap();
    let rev2: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT r.id::text FROM canteiro.budget_revisions r JOIN canteiro.budget_variations v ON v.tenant_id=r.tenant_id AND v.id=r.variation_id WHERE r.budget_id='{budget}' AND v.name='Bloco B'")))
        .fetch_one(&f.admin).await.unwrap();
    let xlsx_file = f
        .service
        .budget_sheet_export(&s.editor.token, &budget, &rev.id, "xlsx", "pt_br")
        .await
        .unwrap();
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::SelectRevision {
            context,
            budget_id: budget.clone(),
            revision_id: rev2.clone(),
        },
    )
    .await
    .unwrap();
    let lease2 = f.open_edit(&s.editor, &rev2).await.unwrap();
    let id = f
        .upload(&s.editor, &budget, &lease2, "copia.xlsx", &xlsx_file.bytes)
        .await;
    f.read_queue().await;
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!((p.inserts, p.rejected), (10_305, 0));
    f.sheet_confirm(&s.editor, &budget, &lease2, &p)
        .await
        .unwrap();
    let second = f.revision(&s.editor, &budget).await;
    assert_eq!(second.id, rev2);
    assert_eq!(second.total, first.total);
    let shape = |r: &RevisionDetail| -> Vec<String> {
        r.rows
            .iter()
            .map(|x| {
                format!(
                    "{}|{}|{}|{}|{}|{}|{}|{}|{}",
                    x.kind,
                    x.number,
                    x.depth,
                    x.code,
                    x.title,
                    x.unit,
                    x.quantity,
                    x.unit_price,
                    x.total_text
                )
            })
            .collect()
    };
    assert_eq!(shape(&second), shape(&first));
    eprintln!("importação de 10.000 serviços (envio, leitura, prévia e aplicação): {elapsed:?}");
    f.close().await;
}

/// Revisão 019, B1: uma célula numérica guardada com expoente extremo (gravada antes da
/// correção do leitor, ou por SQL direto) é rejeitada com o motivo, sem pânico nem
/// alocação, na prévia, em Excluir linhas e em Confirmar.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn stored_hostile_numbers_reach_preview_exclude_and_confirm_without_panic() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp5").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    let id = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "hostil.csv",
            &csv(&services(3, None)),
        )
        .await;
    f.read_queue().await;
    // Quantidade (coluna F, índice 5) das linhas 4, 5 e 6 com textos fora do formato.
    for (line, n) in [
        (4, "1E-2147483648"),
        (5, "1E2147483647"),
        (6, "9E-99999999999999999999"),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_sheet_import_rows SET cells=jsonb_set(cells,'{{5}}','{{\"n\":\"{n}\"}}') WHERE import_id='{id}' AND line={line}; COMMIT")))
            .execute(&f.admin).await.unwrap();
    }
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    for line in [4, 5, 6] {
        let l = p.lines.iter().find(|l| l.line == line).unwrap();
        assert_eq!(l.action, "rejected", "linha {line}");
        assert!(
            l.issues.iter().any(|i| i.starts_with(&format!("F{line}"))),
            "{:?}",
            l.issues
        );
    }
    assert!(!p.can_confirm);
    // Confirmar com a prévia que tem rejeições: recusado, nada importado.
    assert!(
        f.sheet_confirm(&s.editor, &budget, &lease, &p)
            .await
            .is_err()
    );
    assert_eq!(f.items(&rev.id).await, 0);
    // Excluir as três: o restante importa.
    f.import_step(
        &s.editor,
        &budget,
        &lease,
        ImportStep::Exclude {
            import_id: id.clone(),
            lines: vec![4, 5, 6],
            excluded: true,
        },
    )
    .await
    .unwrap();
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!(p.rejected, 0);
    f.sheet_confirm(&s.editor, &budget, &lease, &p)
        .await
        .unwrap();
    f.close().await;
}

/// Revisão 019, M5: dois envios do mesmo arquivo ao mesmo tempo, com chaves de operação
/// diferentes, abrem o mesmo lote, sem mensagem de registro repetido.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn double_upload_of_the_same_file_opens_the_same_lot() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp6").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    let bytes = csv(&services(2, None));
    for _ in 0..5 {
        let step = || ImportStep::Upload {
            file_name: "duplo.csv".into(),
            numeric_convention: "pt_br".into(),
            content_base64: b64(&bytes),
        };
        let (a, b) = tokio::join!(
            f.import_step(&s.editor, &budget, &lease, step()),
            f.import_step(&s.editor, &budget, &lease, step())
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a.subject, b.subject);
    }
    // Revisão 020, N3: o outro envio grava entre a consulta do lote aberto e a inclusão.
    // A inclusão esbarra no índice único, volta ao ponto de salvamento e a mesma
    // transação ainda encontra e abre o lote existente.
    let first = f
        .import_step(
            &s.editor,
            &budget,
            &lease,
            ImportStep::Upload {
                file_name: "duplo.csv".into(),
                numeric_convention: "pt_br".into(),
                content_base64: b64(&bytes),
            },
        )
        .await
        .unwrap();
    crate::auth::organizations::budgets::races::skip_open_check(Uuid::parse_str(&rev.id).unwrap());
    let raced = f
        .import_step(
            &s.editor,
            &budget,
            &lease,
            ImportStep::Upload {
                file_name: "duplo-outra-aba.csv".into(),
                numeric_convention: "pt_br".into(),
                content_base64: b64(&bytes),
            },
        )
        .await
        .unwrap();
    assert_eq!(raced.subject, first.subject, "abre o mesmo lote");
    assert!(
        raced.message.contains("já está em um lote aberto"),
        "{}",
        raced.message
    );
    assert!(
        !crate::auth::organizations::budgets::races::open_check_skipped(
            Uuid::parse_str(&rev.id).unwrap()
        ),
        "o ponto de corrida foi usado"
    );
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.budget_sheet_imports WHERE revision_id='{}'",
            rev.id
        ))
        .await,
        1
    );
    f.close().await;
}

/// Revisão 019, M8: linha oculta e formato que mostra outro valor viram aviso na prévia;
/// o relatório completo da prévia lista todas as linhas e só quem enviou o baixa.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn hidden_rows_are_warned_and_the_full_preview_report_is_downloadable() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("imp7").await;
    let other = f.budget_shop("imp8").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    let sheet = [
        inline(
            1,
            &[
                "Item",
                "Nível",
                "Código",
                "Descrição",
                "Unidade",
                "Quantidade",
                "Preço unitário",
                "Grupo de serviço",
            ],
        ),
        inline(
            2,
            &["1", "Grupo", "", "Grupo fictício", "", "", "", "SG-01"],
        ),
        inline(3, &["1.1", "Etapa", "", "Etapa fictícia"]),
        inline(
            4,
            &["1.1.1", "Serviço", "O-1", "Serviço visível", "m", "2", "3"],
        ),
        inline(
            5,
            &["1.1.2", "Serviço", "O-2", "Serviço oculto", "m", "1", "1"],
        )
        .replace("<row r=\"5\">", "<row r=\"5\" hidden=\"1\">"),
        // Revisão 020, N5: texto que uma planilha leria como fórmula sai neutralizado.
        inline(6, &["1.2", "Etapa", "", "=1+1"]),
        inline(7, &["1.3", "Etapa", "", "@SOMA(A1)"]),
    ]
    .concat();
    let id = f
        .upload(
            &s.editor,
            &budget,
            &lease,
            "oculta.xlsx",
            &xlsx(&sheet, &[]),
        )
        .await;
    f.read_queue().await;
    let p = f.sheet_preview(&s.editor, &budget, &id).await;
    assert_eq!(p.inserts, 6);
    assert!(
        p.file_notes
            .iter()
            .any(|n| n.contains("1 linha oculta na planilha (5). Ela entra")),
        "{:?}",
        p.file_notes
    );
    let report = f
        .service
        .budget_sheet_import_report(&s.editor.token, &id)
        .await
        .unwrap();
    let text = String::from_utf8(report.bytes).unwrap();
    assert!(report.file_name.ends_with(".csv"));
    for expected in [
        "Linha;Item;Nível;Resultado",
        "5;1.1.2;Serviço;Inclui;O-2 Serviço oculto",
        "linha oculta",
        ";'=1+1",
        ";'@SOMA(A1)",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(
        !text.contains(";=1+1") && !text.contains(";@SOMA"),
        "{text}"
    );
    // O download do relatório fica no histórico, como a exportação, sem o conteúdo.
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT after::text FROM canteiro.audit_events WHERE action='budget_sheet_import_report_downloaded' AND entity_id=$1",
    )
    .bind(Uuid::parse_str(&id).unwrap())
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(audited.len(), 1, "{audited:?}");
    assert!(
        audited[0].contains("sha256") && !audited[0].contains("Serviço oculto"),
        "{audited:?}"
    );
    // Quem só consulta, o administrador e outra empresa não baixam o relatório.
    for (who, code) in [
        (&s.viewer, "budget_unavailable"),
        (&s.admin, "budget_unavailable"),
        (&other.admin, "budget_unavailable"),
    ] {
        error(
            f.service.budget_sheet_import_report(&who.token, &id).await,
            code,
        );
    }
    f.close().await;
}
