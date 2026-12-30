use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use canteiro_contracts::{
    measurement_finalization::{BoundReviewEvent, MeasurementAuthority},
    measurement_review::ReviewTarget,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion,
    contracts::{AdjustmentMode, ContractRegime},
    measurement_adjustment::{
        AdjustmentBase, AdjustmentCalculation, AdjustmentDocument, AdjustmentWindow, IndexQuality,
        IndexTerms, Observation, ObservationInput, calculate,
    },
    measurement_calculation::{
        AccumulatedInput, MeasurementBasis, MeasurementBasisLine, MeasurementInput,
        MeasurementInputLine, MeasurementReference, StageAllocationBasis,
    },
    measurement_finalization::totals,
    measurement_records::{
        Competence, ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose,
        ScheduleStatus,
    },
    measurement_review::{Commission, EvidenceDocument, ReviewPhotoRef},
    units::MeasureUnit,
};
use std::{fs, path::Path};

fn entity(n: u16) -> EntityId {
    format!("db540000-6f42-493a-b720-00000000{n:04x}")
        .parse()
        .unwrap()
}

fn date(s: &str) -> CivilDate {
    s.parse().unwrap()
}

fn source(global: bool, lines: usize) -> BookSource {
    let work = entity(3);
    let contract = entity(4);
    let measurement = entity(5);
    let actor: ActorId = entity(9).to_string().parse().unwrap();
    let current = date("2026-11-20");
    let basis = MeasurementBasis {
        policy: Default::default(),
        reference: MeasurementReference {
            tenant_id: entity(1).to_string().parse().unwrap(),
            work_id: work,
            contract_id: contract,
            contract_version: 4,
            global_plan_version: global.then_some(1),
            budget_approval_id: entity(8),
            budget_revision: 2,
        },
        regime: if global {
            ContractRegime::GlobalPrice
        } else {
            ContractRegime::UnitPrice
        },
        instruments: vec![],
        cancelled: vec![],
        lines: (1..=lines)
            .map(|i| MeasurementBasisLine {
                id: format!("SERV-{i:04}"),
                group: "Pavimentação".into(),
                label: if i == 1 {
                    "=2+2 descrição literal".into()
                } else {
                    format!("Execução de ensaio {i:04}")
                },
                terms: if global {
                    MeasurementTerms::Global {
                        base: "100000".parse().unwrap(),
                        acceptance: "Entrega física aferida".into(),
                        items: vec![StageAllocationBasis {
                            id: format!("RATEIO-{i:04}"),
                            label: "Serviço interno".into(),
                            contracted: "100000".parse().unwrap(),
                        }],
                    }
                } else {
                    MeasurementTerms::Unit {
                        service_key: format!("SERV-{i:04}"),
                        contracted: "100".parse().unwrap(),
                        unit: MeasureUnit::Unit,
                        unit_price: "10".parse().unwrap(),
                        priced_on: date("2025-10-18"),
                    }
                },
                instrument: None,
            })
            .collect(),
    };
    let input = |value: &str| MeasurementInput {
        lines: basis
            .lines
            .iter()
            .map(|l| MeasurementInputLine {
                id: l.id.clone(),
                accumulated: if global {
                    AccumulatedInput::Percent {
                        value: value.parse().unwrap(),
                    }
                } else {
                    AccumulatedInput::Quantity {
                        value: value.parse().unwrap(),
                        unit: MeasureUnit::Unit,
                    }
                },
            })
            .collect(),
    };
    let prev = basis.calculate(&input("20"), None).unwrap();
    let next = basis
        .calculate(&input(if global { "45" } else { "35" }), Some(&prev))
        .unwrap();
    let adjustment_window = AdjustmentWindow {
        starts_on: current,
        ends_on: current,
        measurement_version: 2,
        review_version: Some(1),
    };
    let adjustment = if global {
        let series = "Série fictícia do contrato";
        let proof = AdjustmentDocument {
            id: entity(15),
            version: 1,
            sha256: "b".repeat(64),
        };
        let observations = [("2024-12-01", "100"), ("2026-01-01", "102")]
            .into_iter()
            .enumerate()
            .map(|(n, (day, value))| {
                let month = date(day);
                (
                    (series.to_owned(), month),
                    Observation {
                        value: ObservationInput {
                            source: series.into(),
                            competence: month,
                            value: value.parse().unwrap(),
                            quality: IndexQuality::Published,
                            published_on: month,
                        },
                        revision: n as i64 + 1,
                        document: proof.clone(),
                    },
                )
            })
            .collect();
        let bases = next
            .lines
            .iter()
            .map(|r| AdjustmentBase {
                id: r.id.clone(),
                label: r.label.clone(),
                service_id: None,
                terms: IndexTerms {
                    source: series.into(),
                    price_base_on: date("2024-12-15"),
                    reference_on: date("2025-01-10"),
                    interval_months: 12,
                    allow_negative: false,
                },
                base: r.period_amount,
            })
            .collect::<Vec<_>>();
        calculate(
            AdjustmentMode::PerWork,
            adjustment_window,
            &bases,
            &observations,
            &BTreeMap::new(),
        )
        .unwrap()
    } else {
        AdjustmentCalculation::not_applicable(adjustment_window)
    };
    let older = totals(&prev, "0".parse().unwrap(), None).unwrap();
    let current_totals = totals(&next, adjustment.amount, Some(older)).unwrap();
    let photo = ReviewPhoto {
        reference: ReviewPhotoRef {
            diary: entity(11),
            diary_version: EntityVersion::INITIAL,
            document: EvidenceDocument {
                id: entity(12),
                version: EntityVersion::INITIAL,
            },
        },
        diary_day: current,
        captured_on: current,
        group: "Pavimentação".into(),
        name: "foto-sintetica-rgba.png".into(),
        sha256: "a".repeat(64),
    };
    let snapshot = FinalizationSnapshot {
        id: entity(2),
        target: ReviewTarget {
            work,
            contract,
            measurement,
        },
        source_version: EntityVersion::new(2).unwrap(),
        definitive_version: EntityVersion::new(3).unwrap(),
        review_version: EntityVersion::INITIAL,
        commission_version: EntityVersion::INITIAL,
        sequence: 2,
        contract_label: "Contrato privado sintético".into(),
        work_label: "Pavimentação de ensaio".into(),
        schedule_version: 1,
        header: HeaderInput {
            starts_on: current,
            ends_on: current,
            competence: Competence::for_day(current),
            kind: MeasurementKind::Financial,
            purpose: if global {
                MeasurementPurpose::Final
            } else {
                MeasurementPurpose::Partial
            },
            rhythm: Some(ExecutionRhythm::Regular),
            schedule_status: Some(ScheduleStatus::OnSchedule),
            physical_percent: None,
            explanation: "Medição para conferência de exportação".into(),
            evidence: vec![],
        },
        previous: None,
        position: next,
        adjustment,
        commission: Commission {
            direct_execution: false,
            requires_consultant: false,
            members: vec![],
        },
        review_events: vec![BoundReviewEvent {
            version: EntityVersion::INITIAL,
            actor_id: actor,
            recorded_at: "2026-11-21T12:00:00Z".into(),
            event: ReviewEvent::PhotoAttached {
                photo: photo.clone(),
            },
        }],
        totals: current_totals,
        authority: MeasurementAuthority {
            version: 1,
            threshold: "900".parse().unwrap(),
            approvals_above_threshold: 2,
        },
        consolidator: actor,
        conflicted: vec![],
        position_as_of: "2026-11-21T12:00:00Z".into(),
        recorded_at: "2026-11-21T13:00:00Z".into(),
    };
    let png=STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAYAAACddGYaAAAAI0lEQVR4nGOUtvP5P9Hra+CsP44pDP////8fEJXCwMDw/z8AplUNCte6fmAAAAAASUVORK5CYII=").unwrap();
    BookSource {
        snapshot,
        organization: "Empresa sintética de exportação".into(),
        requested_at: "2026-11-22T12:00:00Z".into(),
        payment: if global {
            BookPayment::AwaitingFinalReceipt
        } else {
            BookPayment::Released
        },
        release: (!global).then(|| (entity(10).to_string(), current_totals.period)),
        images: vec![BookImage {
            photo,
            kind: "image/png".into(),
            bytes: png,
        }],
    }
}

// Reader independent of the writer and of any application type. Confers both
// Excel's actual cell type and the stored bytes after unpacking the container.
fn extract_part<'a>(xlsx: &'a [u8], wanted: &str) -> &'a str {
    let mut cursor = 0;
    loop {
        let header = &xlsx[cursor..cursor + 30];
        assert_eq!(&header[..4], b"PK\x03\x04", "Missing part {wanted}");
        assert_eq!(u16::from_le_bytes(header[8..10].try_into().unwrap()), 0);
        let length = u32::from_le_bytes(header[18..22].try_into().unwrap()) as usize;
        let name_size = u16::from_le_bytes(header[26..28].try_into().unwrap()) as usize;
        let extras = u16::from_le_bytes(header[28..30].try_into().unwrap()) as usize;
        let name = &xlsx[cursor + 30..cursor + 30 + name_size];
        let start = cursor + 30 + name_size + extras;
        cursor = start + length;
        if name == wanted.as_bytes() {
            return std::str::from_utf8(&xlsx[start..cursor]).unwrap();
        }
    }
}

fn open_pdf(bytes: &[u8]) -> (lopdf::Document, String) {
    let document = lopdf::Document::load_mem(bytes).unwrap();
    let numbers: Vec<_> = document.get_pages().keys().copied().collect();
    let text = document.extract_text(&numbers).unwrap();
    (document, text)
}

fn evidence(name: &str, pdf: &[u8], xlsx: &[u8]) {
    if let Some(directory) = std::env::var_os("CANTEIRO_BOOK_TEST_EVIDENCE") {
        let path = Path::new(&directory);
        fs::create_dir_all(path).unwrap();
        fs::write(path.join(format!("{name}.pdf")), pdf).unwrap();
        fs::write(path.join(format!("{name}.xlsx")), xlsx).unwrap();
    }
}

#[test]
fn measurement_book_unit_and_global_reconcile_after_independent_read() {
    let (unit_pdf, unit_xlsx) = render(source(false, 1)).unwrap();
    let (d, unit) = open_pdf(&unit_pdf);
    assert!(unit.contains("Solicitação de pagamento"));
    assert!(unit.contains("150,00"));
    assert!(unit.contains("350,00"));
    assert!(unit.contains("Pavimentação"));
    assert!(unit.contains("foto-sintetica-rgba.png"));
    assert!(
        d.objects
            .values()
            .any(|obj| obj.as_stream().is_ok_and(|stream| stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|o| o.as_name().is_ok_and(|name| name == b"Image"))))
    );
    let capa = extract_part(&unit_xlsx, "xl/worksheets/sheet1.xml");
    assert!(capa.contains("C360-DECIMAL-1") && capa.contains("2026-11-22T12:00:00Z"));
    let quant = extract_part(&unit_xlsx, "xl/worksheets/sheet3.xml");
    assert!(quant.contains("r=\"N2\" s=\"1\" t=\"n\"><v>150.00</v>"));
    assert!(quant.contains("r=\"I2\" s=\"0\" t=\"n\"><v>35</v>"));
    assert!(quant.contains("=2+2 descrição literal") && !quant.contains("<f"));
    evidence("caderno-unitario", &unit_pdf, &unit_xlsx);

    let (global_pdf, global_xlsx) = render(source(true, 1)).unwrap();
    let (_, global) = open_pdf(&global_pdf);
    assert!(
        global.contains("Aguardando recebimento final")
            && !global.contains("Solicitação de pagamento")
    );
    assert!(
        global.contains("25.000,00")
            && global.contains("25.500,00")
            && global.contains("Rateio informativo")
    );
    let quant = extract_part(&global_xlsx, "xl/worksheets/sheet3.xml");
    assert!(quant.contains("r=\"N2\" s=\"1\" t=\"n\"><v>25000.00</v>"));
    let tab = extract_part(&global_xlsx, "xl/worksheets/sheet4.xml");
    assert!(tab.contains("r=\"K2\" s=\"1\" t=\"n\"><v>500.00</v>"));
    assert!(tab.contains("r=\"K3\" s=\"1\" t=\"n\"><v>500.00</v>"));
    evidence("caderno-global-final", &global_pdf, &global_xlsx);
}

#[test]
fn measurement_book_paginates_limits_and_rejects_inconsistent_values() {
    let large = source(false, 120);
    let (pdf, xlsx) = render(large).unwrap();
    let (document, read) = open_pdf(&pdf);
    assert!(document.get_pages().len() > 22);
    assert!(read.contains("SUMÁRIO") && read.contains("SERV-0001") && read.contains("SERV-0120"));
    assert!(read.contains(&format!(
        "Página {} / {}",
        document.get_pages().len(),
        document.get_pages().len()
    )));
    let quant = extract_part(&xlsx, "xl/worksheets/sheet3.xml");
    assert_eq!(quant.matches("<row ").count(), 121);
    assert!(quant.contains("SERV-0120"));
    let mut invalid = source(false, 1);
    invalid.snapshot.totals.period = "500".parse().unwrap();
    assert!(matches!(render(invalid), Err(RenderError::Snapshot)));
}
