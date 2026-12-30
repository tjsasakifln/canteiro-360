use crate::projects::{field, form_context};
use canteiro_contracts::work_quality::{QualityChange, QualityCommand};
use canteiro_domain::work_quality::{
    QualityAttachment, QualityAttachmentKind, QualityCorrection, QualityDraft, QualityKind,
    RelatedRevision,
};
use std::{collections::BTreeMap, str::FromStr};

type Data = BTreeMap<String, String>;

fn parse_value<T: FromStr>(data: &Data, name: &str, label: &str) -> Result<T, String> {
    field(data, name)
        .parse()
        .map_err(|_| format!("Confira {label}."))
}
fn optional<T: FromStr>(data: &Data, name: &str, label: &str) -> Result<Option<T>, String> {
    if field(data, name).trim().is_empty() {
        Ok(None)
    } else {
        parse_value(data, name, label).map(Some)
    }
}
fn text(data: &Data, name: &str) -> String {
    field(data, name).trim().to_owned()
}

fn reference(value: &str, label: &str) -> Result<RelatedRevision, String> {
    let mut fields = value.split_whitespace();
    let id = fields.next().and_then(|v| v.parse().ok());
    let version = fields.next().and_then(|v| v.parse().ok());
    match (id, version, fields.next()) {
        (Some(id), Some(version), None) => Ok(RelatedRevision { id, version }),
        _ => Err(format!(
            "Informe o identificador e a versão de {label}, separados por espaço."
        )),
    }
}

fn attachments(
    data: &Data,
    name: &str,
    kind: QualityAttachmentKind,
) -> Result<Vec<QualityAttachment>, String> {
    field(data, name)
        .lines()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|line| {
            let value = reference(line, "cada anexo")?;
            Ok(QualityAttachment {
                document_id: value.id,
                version: value.version,
                kind,
            })
        })
        .take(21)
        .collect()
}

pub(super) fn parse(data: &Data) -> Result<QualityCommand, String> {
    let change = match field(data, "action") {
        "save" => {
            let mut docs = attachments(data, "evidence_docs", QualityAttachmentKind::Evidence)?;
            docs.extend(attachments(data, "photos", QualityAttachmentKind::Photo)?);
            docs.extend(attachments(
                data,
                "report",
                QualityAttachmentKind::FormalReport,
            )?);
            let project = field(data, "project").trim();
            let diary = field(data, "diary").trim();
            QualityChange::Save {
                draft: QualityDraft {
                    kind: match field(data, "kind") {
                        "nonconformity" => QualityKind::Nonconformity,
                        "warning" => QualityKind::Warning,
                        _ => return Err("Selecione o tipo de ocorrência.".into()),
                    },
                    title: text(data, "title"),
                    facts: text(data, "facts"),
                    requirement: text(data, "requirement"),
                    occurred_on: parse_value(data, "occurred_on", "a data do fato")?,
                    due_on: parse_value(data, "due_on", "o prazo")?,
                    responsible: parse_value(data, "responsible", "o responsável")?,
                    service_id: (!field(data, "service_id").is_empty())
                        .then(|| text(data, "service_id")),
                    project: (!project.is_empty())
                        .then(|| reference(project, "projeto"))
                        .transpose()?,
                    diary: (!diary.is_empty())
                        .then(|| reference(diary, "diário"))
                        .transpose()?,
                    attachments: docs,
                },
            }
        }
        "correct" => {
            let mut evidence =
                attachments(data, "correction_evidence", QualityAttachmentKind::Evidence)?;
            evidence.extend(attachments(
                data,
                "correction_photos",
                QualityAttachmentKind::Photo,
            )?);
            QualityChange::Correct {
                correction: QualityCorrection {
                    description: text(data, "correction"),
                    evidence,
                },
            }
        }
        "accept" => QualityChange::Accept {
            note: text(data, "note"),
        },
        "dispatch" => QualityChange::Dispatch {
            recipient: parse_value(data, "recipient", "o destinatário")?,
            confirmed_email: text(data, "confirmed_email"),
        },
        "reply" => QualityChange::Reply {
            answer: text(data, "answer"),
        },
        _ => return Err("Selecione a ação antes de salvar.".into()),
    };
    Ok(QualityCommand {
        context: form_context(data)?,
        work_id: parse_value(data, "work_id", "a obra")?,
        contract_id: parse_value(data, "contract_id", "o contrato")?,
        occurrence_id: parse_value(data, "occurrence_id", "a ocorrência")?,
        expected_version: optional(data, "expected_version", "a revisão")?,
        operation_key: text(data, "operation_key"),
        reason: text(data, "reason"),
        change,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_requires_exact_document_and_revision() {
        let mut map = Data::new();
        map.insert(
            "report".into(),
            "10000000-0000-4000-8000-000000000001 2".into(),
        );
        assert_eq!(
            attachments(&map, "report", QualityAttachmentKind::FormalReport).unwrap()[0]
                .version
                .get(),
            2
        );
        map.insert(
            "report".into(),
            "10000000-0000-4000-8000-000000000001".into(),
        );
        assert!(attachments(&map, "report", QualityAttachmentKind::FormalReport).is_err());
    }
}
