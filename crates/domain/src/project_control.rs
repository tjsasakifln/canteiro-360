//! OP24, issues 55 e 57. Revisão, solicitação, risco, problema e mudança são
//! fatos do projeto. Efeito em contrato, prazo ou custo exige o ato próprio.
use crate::{
    CivilDate, EntityId,
    decimal::Money,
    maintenance::keyed,
    measurement_review::{EvidenceDocument, valid_text},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

keyed!(RecordKind {
    Design => "design", "Documento de projeto";
    Revision => "revision", "Revisão";
    Distribution => "distribution", "Distribuição";
    Grant => "grant", "Concessão de consulta";
    Rfi => "rfi", "Solicitação técnica";
    Risk => "risk", "Risco";
    Issue => "issue", "Problema";
    Change => "change", "Mudança";
});
keyed!(RecordState {
    Active => "active", "Ativo";
    Drafting => "drafting", "Em elaboração";
    Reviewing => "reviewing", "Em revisão";
    Returned => "returned", "Devolvido";
    Approved => "approved", "Aprovado";
    Issued => "issued", "Emitido para uso";
    Superseded => "superseded", "Substituído";
    Sent => "sent", "Enviado, sem confirmação";
    Acknowledged => "acknowledged", "Recebimento confirmado";
    Revoked => "revoked", "Revogado";
    Open => "open", "Em aberto";
    Answered => "answered", "Respondido";
    Closed => "closed", "Encerrado";
    Occurred => "occurred", "Ocorreu";
    Resolved => "resolved", "Resolvido com evidência";
    Draft => "draft", "Rascunho";
    Submitted => "submitted", "Aguardando decisão";
    Rejected => "rejected", "Recusado";
    Implemented => "implemented", "Implantado";
});
keyed!(RiskResponse {
    Avoid => "avoid", "Evitar";
    Mitigate => "mitigate", "Reduzir";
    Transfer => "transfer", "Transferir";
    Accept => "accept", "Aceitar";
});
keyed!(RevisionUse {
    Diary => "diary", "Diário de obra";
    Quality => "quality", "Qualidade";
    Amendment => "amendment", "Proposta de alteração contratual";
});

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ControlError {
    #[error("Informe disciplina, código e título do documento.")]
    Design,
    #[error("Identifique a revisão e descreva o que mudou em relação à anterior.")]
    Revision,
    #[error("Escolha ao menos uma disciplina ou um documento, com prazo de hoje em diante.")]
    Grant,
    #[error("Descreva o assunto e a pergunta, com responsável e prazo de hoje em diante.")]
    Rfi,
    #[error("Informe causa, efeito, resposta, responsável, prazo e notas de 1 a 5.")]
    Risk,
    #[error("Informe o problema, a ação corretiva, o responsável e o prazo.")]
    Issue,
    #[error("Descreva a mudança, seu motivo e o efeito no escopo.")]
    Change,
    #[error("Escreva a resposta ou a decisão.")]
    Answer,
}

fn check(ok: bool, error: ControlError) -> Result<(), ControlError> {
    if ok { Ok(()) } else { Err(error) }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignInput {
    pub discipline: String,
    pub code: String,
    pub title: String,
}
impl DesignInput {
    pub fn validate(&self) -> Result<(), ControlError> {
        check(
            valid_text(&self.discipline, 2, 80)
                && valid_text(&self.code, 1, 60)
                && valid_text(&self.title, 2, 200),
            ControlError::Design,
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionInput {
    pub label: String,
    /// O que mudou, uma alteração por linha.
    pub changes: Vec<String>,
}
impl RevisionInput {
    pub fn validate(&self) -> Result<(), ControlError> {
        check(
            valid_text(&self.label, 1, 20)
                && !self.changes.is_empty()
                && self.changes.len() <= 60
                && self.changes.iter().all(|c| valid_text(c, 2, 400)),
            ControlError::Revision,
        )
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantInput {
    pub disciplines: BTreeSet<String>,
    pub designs: BTreeSet<EntityId>,
}
impl GrantInput {
    pub fn validate(&self, until: CivilDate, today: CivilDate) -> Result<(), ControlError> {
        check(
            !(self.disciplines.is_empty() && self.designs.is_empty())
                && self.disciplines.len() <= 40
                && self.designs.len() <= 200
                && self.disciplines.iter().all(|d| valid_text(d, 2, 80))
                && until >= today,
            ControlError::Grant,
        )
    }
    pub fn covers(&self, design: EntityId, discipline: &str) -> bool {
        self.designs.contains(&design)
            || self
                .disciplines
                .iter()
                .any(|d| d.trim().to_lowercase() == discipline.trim().to_lowercase())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfiInput {
    pub subject: String,
    pub question: String,
    pub revision: Option<EntityId>,
    #[serde(default)]
    pub answer: Option<String>,
    /// Mudança de escopo aberta pela resposta, para decisão própria.
    #[serde(default)]
    pub change: Option<EntityId>,
}
impl RfiInput {
    pub fn validate(&self, due: CivilDate, today: CivilDate) -> Result<(), ControlError> {
        check(
            valid_text(&self.subject, 2, 200)
                && valid_text(&self.question, 5, 4_000)
                && self.answer.is_none()
                && self.change.is_none()
                && due >= today,
            ControlError::Rfi,
        )
    }
}
pub fn validate_answer(text: &str) -> Result<(), ControlError> {
    check(valid_text(text, 2, 4_000), ControlError::Answer)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiskInput {
    pub title: String,
    pub cause: String,
    pub effect: String,
    pub probability: u8,
    pub impact: u8,
    pub response: RiskResponse,
    pub action: String,
    /// Avaliação interna. Não é custo previsto nem realizado.
    pub exposure: Option<Money>,
}
impl RiskInput {
    pub fn validate(&self) -> Result<(), ControlError> {
        check(
            valid_text(&self.title, 2, 200)
                && valid_text(&self.cause, 2, 1_000)
                && valid_text(&self.effect, 2, 1_000)
                && valid_text(&self.action, 2, 1_000)
                && (1..=5).contains(&self.probability)
                && (1..=5).contains(&self.impact)
                && self.exposure.is_none_or(|v| !v.value().is_negative()),
            ControlError::Risk,
        )
    }
    pub const fn score(&self) -> u8 {
        self.probability * self.impact
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssueInput {
    pub title: String,
    pub description: String,
    pub occurred_on: CivilDate,
    pub decision: String,
    pub action: String,
    /// Risco que se confirmou, quando houver.
    pub risk: Option<EntityId>,
}
impl IssueInput {
    pub fn validate(&self, today: CivilDate) -> Result<(), ControlError> {
        check(
            valid_text(&self.title, 2, 200)
                && valid_text(&self.description, 5, 4_000)
                && valid_text(&self.action, 2, 1_000)
                && (self.decision.trim().is_empty() || valid_text(&self.decision, 2, 1_000))
                && self.occurred_on <= today,
            ControlError::Issue,
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeInput {
    pub title: String,
    pub motive: String,
    pub scope_effect: String,
    pub days: i32,
    /// Estimativa. Só um aditivo próprio altera o valor contratado.
    pub cost: Option<Money>,
    pub documents_effect: String,
    /// Solicitação, risco ou problema que originou a mudança.
    pub origin: Option<EntityId>,
    /// Proposta de alteração contratual que trata o efeito, quando houver.
    #[serde(default)]
    pub proposal: Option<EntityId>,
}
impl ChangeInput {
    pub fn validate(&self) -> Result<(), ControlError> {
        check(
            valid_text(&self.title, 2, 200)
                && valid_text(&self.motive, 5, 2_000)
                && valid_text(&self.scope_effect, 2, 2_000)
                && (self.documents_effect.trim().is_empty()
                    || valid_text(&self.documents_effect, 2, 1_000))
                && (-3_650..=3_650).contains(&self.days),
            ControlError::Change,
        )
    }
    /// Efeito que não se realiza sem instrumento contratual.
    pub fn needs_instrument(&self) -> bool {
        self.days != 0 || self.cost.is_some_and(|c| !c.value().is_zero())
    }
}

/// Evidência aceita em cada passagem que a exige.
pub fn evidence_required(kind: RecordKind, to: RecordState) -> bool {
    matches!(
        (kind, to),
        (RecordKind::Issue, RecordState::Resolved) | (RecordKind::Change, RecordState::Implemented)
    )
}
pub type Evidence = Option<EvidenceDocument>;

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> EntityId {
        EntityId::from_uuid(uuid::Uuid::from_u128(n)).unwrap()
    }
    fn day(v: &str) -> CivilDate {
        v.parse().unwrap()
    }

    #[test]
    fn a_grant_covers_only_its_disciplines_and_documents() {
        let grant = GrantInput {
            disciplines: ["Estrutura".into()].into(),
            designs: [id(7)].into(),
        };
        assert!(grant.covers(id(1), " estrutura "));
        assert!(grant.covers(id(7), "Hidráulica"));
        assert!(!grant.covers(id(1), "Hidráulica"));
        let today = day("2030-05-01");
        grant.validate(today, today).unwrap();
        assert!(grant.validate(day("2030-04-30"), today).is_err());
        assert!(GrantInput::default().validate(today, today).is_err());
    }

    #[test]
    fn a_revision_must_say_what_changed() {
        let mut r = RevisionInput {
            label: "R01".into(),
            changes: vec![],
        };
        assert_eq!(r.validate(), Err(ControlError::Revision));
        r.changes.push("Viga V3 passou de 40 para 50 cm".into());
        r.validate().unwrap();
    }

    #[test]
    fn a_change_with_time_or_cost_needs_its_own_instrument() {
        let mut c = ChangeInput {
            title: "Trocar fundação".into(),
            motive: "Sondagem indicou solo mole".into(),
            scope_effect: "Estacas no lugar de sapatas".into(),
            days: 0,
            cost: Some("0".parse().unwrap()),
            documents_effect: String::new(),
            origin: None,
            proposal: None,
        };
        c.validate().unwrap();
        assert!(!c.needs_instrument());
        c.days = 5;
        assert!(c.needs_instrument());
        c.days = 4_000;
        assert!(c.validate().is_err());
    }

    #[test]
    fn risk_scores_need_the_declared_scale_and_an_action() {
        let mut r = RiskInput {
            title: "Chuva".into(),
            cause: "Estação úmida".into(),
            effect: "Atraso na terraplenagem".into(),
            probability: 4,
            impact: 5,
            response: RiskResponse::Mitigate,
            action: "Antecipar drenagem".into(),
            exposure: None,
        };
        r.validate().unwrap();
        assert_eq!(r.score(), 20);
        r.impact = 6;
        assert!(r.validate().is_err());
    }
}
