use super::*;
use canteiro_domain::{
    ActorId,
    work_quality::{QualityDraft, QualityRevision},
};

fn entity(n: u8) -> EntityId {
    format!("20000000-0000-4000-8000-{n:012}").parse().unwrap()
}
fn fake_page(stale: bool) -> QualityPage {
    let work = entity(1);
    let contract = entity(2);
    let occurrence = entity(3);
    let responsible: ActorId = "10000000-0000-4000-8000-000000000001".parse().unwrap();
    let maker: ActorId = "10000000-0000-4000-8000-000000000002".parse().unwrap();
    let date = "2026-11-25".parse().unwrap();
    let report = QualityAttachment {
        document_id: entity(9),
        version: EntityVersion::INITIAL,
        kind: QualityAttachmentKind::FormalReport,
    };
    let record = QualityStaffView {
        id: occurrence,
        version: EntityVersion::new(2).unwrap(),
        actor: maker,
        revision: QualityRevision::save(
            None,
            maker,
            QualityDraft {
                kind: QualityKind::Warning,
                title: "Vedação na passagem de tubulação".into(),
                facts: "A vistoria encontrou abertura no trecho sul.".into(),
                requirement: "Detalhe de vedação do projeto de ensaio.".into(),
                occurred_on: date,
                due_on: "2026-12-08".parse().unwrap(),
                responsible,
                service_id: None,
                project: None,
                diary: None,
                attachments: vec![report],
            },
        )
        .unwrap(),
        recorded_at: "2026-11-25T14:00:00Z".into(),
        reason: "Registro sintético".into(),
        responsible_name: "campo@example.test".into(),
        can_edit: true,
        can_correct: false,
        can_accept: false,
        can_dispatch: true,
        dispatch: None,
    };
    let context = ReliabilityScope {
        organization_id: entity(4).to_string(),
        context_version: 3,
    };
    let draft = if stale {
        BTreeMap::from([
            ("occurrence_id".into(), occurrence.to_string()),
            ("expected_version".into(), "1".into()),
            ("action".into(), "save".into()),
            ("operation_key".into(), "tentativa-anterior".into()),
            ("organization_id".into(), context.organization_id.clone()),
            (
                "context_version".into(),
                context.context_version.to_string(),
            ),
            (
                "facts".into(),
                "Rascunho preservado <teste & inspeção>".into(),
            ),
        ])
    } else {
        BTreeMap::new()
    };
    QualityPage {
        context: QualityContext {
            context: Some(context),
            csrf: "token-sintetico".into(),
            organization_name: "Empresa sintética de fiscalização".into(),
            works: vec![QualityChoice {
                id: work.to_string(),
                name: "Obra A · ampliação".into(),
            }],
            contracts: vec![QualityChoice {
                id: contract.to_string(),
                name: "Contrato de ensaio A".into(),
            }],
            people: vec![QualityChoice {
                id: responsible.to_string(),
                name: "campo@example.test".into(),
            }],
            recipients: vec![QualityChoice {
                id: entity(5).to_string(),
                name: "contratada@example.test".into(),
            }],
            services: vec![],
            documents: vec![QualityChoice {
                id: format!("{} 1", report.document_id),
                name: "Advertência.pdf · versão 1".into(),
            }],
            can_create: true,
            staff: true,
            rows: vec![QualityView::Staff(Box::new(record))],
        },
        work: Some(work),
        contract: Some(contract),
        occurrence: None,
        new_occurrence: entity(6).to_string(),
        operation_keys: (0..8).map(|n| format!("acao-sintetica-{n}")).collect(),
        error: stale.then_some("Esta revisão mudou desde a abertura do formulário.".into()),
        draft,
    }
}

#[test]
fn native_forms_have_independent_attempts_and_keep_stale_work_for_manual_review() {
    let screen = render(fake_page(false));
    assert_eq!(screen.matches("name=\"operation_key\"").count(), 3);
    let mut keys = std::collections::BTreeSet::new();
    for chunk in screen.split("name=\"operation_key\" value=\"").skip(1) {
        keys.insert(chunk.split('"').next().unwrap());
    }
    assert_eq!(keys.len(), 3);
    assert!(screen.contains("Autorizar envio da advertência"));
    assert!(screen.contains("Prazo"));
    let stale = render(fake_page(true));
    assert!(stale.contains("Abra a revisão atual em outra aba"));
    assert!(stale.contains("value=\"tentativa-anterior\""));
    assert!(stale.contains("name=\"expected_version\" value=\"1\""));
    assert!(stale.contains("Rascunho preservado &lt;teste &amp; inspeção&gt;"));
    if let Ok(path) = std::env::var("CANTEIRO_SYNTHETIC_QUALITY_HTML") {
        std::fs::write(path, stale).unwrap();
    }
}
