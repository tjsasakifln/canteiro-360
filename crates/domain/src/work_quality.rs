//! Qualidade de obra: registrar evidências, comunicação e aceite sem alterar contrato ou caixa.
use crate::{ActorId, CivilDate, EntityId, EntityVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityKind {
    Nonconformity,
    Warning,
}

impl QualityKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Nonconformity => "Não conformidade",
            Self::Warning => "Advertência",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityAttachmentKind {
    Evidence,
    Photo,
    FormalReport,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityAttachment {
    pub document_id: EntityId,
    pub version: EntityVersion,
    pub kind: QualityAttachmentKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelatedRevision {
    pub id: EntityId,
    pub version: EntityVersion,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityDraft {
    pub kind: QualityKind,
    pub title: String,
    pub facts: String,
    pub requirement: String,
    pub occurred_on: CivilDate,
    pub due_on: CivilDate,
    pub responsible: ActorId,
    pub service_id: Option<String>,
    pub project: Option<RelatedRevision>,
    pub diary: Option<RelatedRevision>,
    pub attachments: Vec<QualityAttachment>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityCorrection {
    pub description: String,
    pub evidence: Vec<QualityAttachment>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityAcceptance {
    pub actor: ActorId,
    pub note: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityRevision {
    pub draft: QualityDraft,
    pub originator: ActorId,
    pub author: ActorId,
    pub correction: Option<QualityCorrection>,
    pub acceptance: Option<QualityAcceptance>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QualityError {
    #[error(
        "Informe título, fatos, responsável e prazo. Não conformidade exige requisito e evidência da ocorrência."
    )]
    Facts,
    #[error(
        "Confira os anexos e versões. Use até 20 documentos sem repetição e apenas um relatório formal."
    )]
    Attachments,
    #[error("A advertência precisa de um relatório formal verificado antes de ser enviada.")]
    Report,
    #[error("A ação não cabe neste estado. Uma ocorrência encerrada não pode ser reescrita.")]
    State,
    #[error("Somente o responsável indicado pode apresentar a correção com evidência.")]
    Correction,
    #[error(
        "O aceite exige motivo, evidência de correção e um responsável técnico diferente do autor e do executor da correção."
    )]
    Acceptance,
    #[error("Informe uma resposta factual de 2 a 2.000 caracteres.")]
    Answer,
}

fn text(value: &str, lower: usize, upper: usize, multiline: bool) -> bool {
    let forbidden = |ch: char| {
        (ch.is_control() && !(multiline && matches!(ch, '\n' | '\r' | '\t')))
            || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    value.trim().chars().count() >= lower
        && value.chars().count() <= upper
        && !value.chars().any(forbidden)
}

fn attachments(values: &[QualityAttachment]) -> Result<(), QualityError> {
    let unique: BTreeSet<_> = values.iter().map(|a| (a.document_id, a.version)).collect();
    if values.len() > 20
        || unique.len() != values.len()
        || values
            .iter()
            .filter(|a| a.kind == QualityAttachmentKind::FormalReport)
            .count()
            > 1
    {
        return Err(QualityError::Attachments);
    }
    Ok(())
}

impl QualityDraft {
    fn validate(&self) -> Result<(), QualityError> {
        attachments(&self.attachments)?;
        let nonconformity = self.kind == QualityKind::Nonconformity;
        if !text(&self.title, 2, 160, false)
            || !text(&self.facts, 2, 4_000, true)
            || !text(
                &self.requirement,
                if nonconformity { 2 } else { 0 },
                2_000,
                true,
            )
            || self.due_on < self.occurred_on
            || self
                .service_id
                .as_ref()
                .is_some_and(|id| !text(id, 1, 120, false))
            || nonconformity && self.attachments.is_empty()
        {
            return Err(QualityError::Facts);
        }
        Ok(())
    }
}

impl QualityRevision {
    pub fn save(
        previous: Option<&Self>,
        author: ActorId,
        draft: QualityDraft,
    ) -> Result<Self, QualityError> {
        draft.validate()?;
        if previous.is_some_and(|p| p.acceptance.is_some() || p.draft.kind != draft.kind) {
            return Err(QualityError::State);
        }
        Ok(Self {
            draft,
            originator: previous.map_or(author, |p| p.originator),
            author,
            correction: None,
            acceptance: None,
        })
    }

    pub fn correct(
        &self,
        actor: ActorId,
        correction: QualityCorrection,
    ) -> Result<Self, QualityError> {
        if self.draft.kind != QualityKind::Nonconformity || self.acceptance.is_some() {
            return Err(QualityError::State);
        }
        attachments(&correction.evidence)?;
        if self.draft.responsible != actor
            || correction.evidence.is_empty()
            || !text(&correction.description, 2, 4_000, true)
        {
            return Err(QualityError::Correction);
        }
        if correction.evidence.iter().any(|new| {
            self.draft
                .attachments
                .iter()
                .any(|old| old.document_id == new.document_id && old.version == new.version)
        }) {
            return Err(QualityError::Attachments);
        }
        Ok(Self {
            correction: Some(correction),
            ..self.clone()
        })
    }

    /// A camada de aplicação exige uma concessão vigente de aceite técnico na obra.
    pub fn accept(&self, actor: ActorId, note: String) -> Result<Self, QualityError> {
        if self.draft.kind != QualityKind::Nonconformity || self.acceptance.is_some() {
            return Err(QualityError::State);
        }
        if actor == self.originator
            || actor == self.author
            || actor == self.draft.responsible
            || self
                .correction
                .as_ref()
                .is_none_or(|c| c.evidence.is_empty())
            || !text(&note, 2, 2_000, true)
        {
            return Err(QualityError::Acceptance);
        }
        Ok(Self {
            acceptance: Some(QualityAcceptance { actor, note }),
            ..self.clone()
        })
    }

    pub fn can_dispatch(&self) -> Result<(), QualityError> {
        if self.draft.kind != QualityKind::Warning {
            return Err(QualityError::State);
        }
        if !self
            .draft
            .attachments
            .iter()
            .any(|a| a.kind == QualityAttachmentKind::FormalReport)
        {
            return Err(QualityError::Report);
        }
        Ok(())
    }
}

pub fn quality_answer(value: &str) -> Result<&str, QualityError> {
    if text(value, 2, 2_000, true) {
        Ok(value.trim())
    } else {
        Err(QualityError::Answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(id: u8) -> ActorId {
        format!("10000000-0000-4000-8000-{id:012}").parse().unwrap()
    }
    fn attachment(kind: QualityAttachmentKind) -> QualityAttachment {
        QualityAttachment {
            document_id: "20000000-0000-4000-8000-000000000001".parse().unwrap(),
            version: EntityVersion::new(1).unwrap(),
            kind,
        }
    }
    fn draft(kind: QualityKind) -> QualityDraft {
        QualityDraft {
            kind,
            title: "Junta de teste".into(),
            facts: "A junta está aberta no ponto indicado.".into(),
            requirement: "Junta vedada conforme detalhe de ensaio.".into(),
            occurred_on: "2026-02-01".parse().unwrap(),
            due_on: "2026-02-06".parse().unwrap(),
            responsible: actor(2),
            service_id: None,
            project: None,
            diary: None,
            attachments: vec![attachment(QualityAttachmentKind::Evidence)],
        }
    }

    #[test]
    fn acceptance_requires_independent_review_and_correction_evidence() {
        let original =
            QualityRevision::save(None, actor(1), draft(QualityKind::Nonconformity)).unwrap();
        let note = "Correção conferida no local".to_owned();
        assert_eq!(
            original.accept(actor(3), note.clone()),
            Err(QualityError::Acceptance)
        );
        let mut correction = QualityCorrection {
            description: "Junta refeita.".into(),
            evidence: vec![],
        };
        assert_eq!(
            original.correct(actor(2), correction.clone()),
            Err(QualityError::Correction)
        );
        let mut new_photo = attachment(QualityAttachmentKind::Photo);
        correction.evidence.push(new_photo);
        assert_eq!(
            original.correct(actor(2), correction.clone()),
            Err(QualityError::Attachments)
        );
        new_photo.version = EntityVersion::new(2).unwrap();
        correction.evidence[0] = new_photo;
        assert_eq!(
            original.correct(actor(3), correction.clone()),
            Err(QualityError::Correction)
        );
        let corrected = original.correct(actor(2), correction).unwrap();
        for conflicting in [actor(1), actor(2)] {
            assert_eq!(
                corrected.accept(conflicting, note.clone()),
                Err(QualityError::Acceptance)
            );
        }
        let completed = corrected.accept(actor(3), note).unwrap();
        assert!(completed.acceptance.is_some());
        assert!(original.correction.is_none());
        assert!(corrected.acceptance.is_none());
        assert_eq!(
            QualityRevision::save(Some(&completed), actor(1), completed.draft.clone()),
            Err(QualityError::State)
        );
    }

    #[test]
    fn warning_report_is_exact_and_revising_preserves_old_facts() {
        let mut initial = draft(QualityKind::Warning);
        let incomplete = QualityRevision::save(None, actor(1), initial.clone()).unwrap();
        assert_eq!(incomplete.can_dispatch(), Err(QualityError::Report));
        initial.attachments = vec![attachment(QualityAttachmentKind::FormalReport)];
        let original = QualityRevision::save(None, actor(1), initial.clone()).unwrap();
        assert!(original.can_dispatch().is_ok());
        initial.facts = "Fato adicional registrado em nova visita.".into();
        let amended = QualityRevision::save(Some(&original), actor(1), initial).unwrap();
        assert_ne!(original.draft.facts, amended.draft.facts);
        assert!(original.can_dispatch().is_ok());
    }
}
