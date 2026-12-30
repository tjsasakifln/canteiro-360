//! BR08. Colaboração externa por item, com finalidade, prazo e revogação.
use crate::{CivilDate, decimal::Money, maintenance::keyed, measurement_review::valid_text};
use serde::{Deserialize, Serialize};

keyed!(SharePurpose {
    View => "view", "Consultar o documento";
    Accept => "accept", "Aceitar ou recusar a entrega";
    Upload => "upload", "Enviar um documento";
    Propose => "propose", "Propor execução";
});
keyed!(PortalEventKind {
    Opened => "opened", "Documento aberto";
    Accepted => "accepted", "Entrega aceita";
    Declined => "declined", "Entrega recusada";
    Uploaded => "uploaded", "Documento enviado";
    Proposed => "proposed", "Proposta enviada";
    Revoked => "revoked", "Acesso revogado";
});

impl SharePurpose {
    pub const fn needs_document(self) -> bool {
        matches!(self, Self::View | Self::Accept)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PortalError {
    #[error("Informe título, orientação e um prazo entre hoje e um ano.")]
    Share,
    #[error("Selecione o arquivo que a pessoa vai consultar ou aceitar.")]
    Document,
    #[error("Descreva a proposta, com prazo de 1 a 3.650 dias e valor positivo, se informado.")]
    Proposal,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareInput {
    pub purpose: SharePurpose,
    pub title: String,
    pub message: String,
    pub expires_on: CivilDate,
}

impl ShareInput {
    pub fn validate(&self, today: CivilDate, documented: bool) -> Result<(), PortalError> {
        let left = (self.expires_on.as_naive_date() - today.as_naive_date()).whole_days();
        if !valid_text(&self.title, 2, 200)
            || !valid_text(&self.message, 2, 2_000)
            || !(0..=366).contains(&left)
        {
            return Err(PortalError::Share);
        }
        if self.purpose.needs_document() && !documented {
            return Err(PortalError::Document);
        }
        Ok(())
    }
}

/// Oferta da fornecedora. Não altera contrato, ordem nem preço vigente.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub description: String,
    pub days: u32,
    pub amount: Option<Money>,
}

impl Proposal {
    pub fn validate(&self) -> Result<(), PortalError> {
        if valid_text(&self.description, 5, 4_000)
            && (1..=3_650).contains(&self.days)
            && self
                .amount
                .is_none_or(|v| !v.value().is_zero() && !v.value().is_negative())
        {
            Ok(())
        } else {
            Err(PortalError::Proposal)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_has_purpose_deadline_and_the_exact_document() {
        let today: CivilDate = "2030-01-10".parse().unwrap();
        let mut s = ShareInput {
            purpose: SharePurpose::Accept,
            title: "Projeto executivo".into(),
            message: "Confira e responda".into(),
            expires_on: "2030-01-20".parse().unwrap(),
        };
        s.validate(today, true).unwrap();
        assert_eq!(s.validate(today, false), Err(PortalError::Document));
        s.expires_on = "2030-01-09".parse().unwrap();
        assert_eq!(s.validate(today, true), Err(PortalError::Share));
        s.expires_on = "2031-02-10".parse().unwrap();
        assert_eq!(s.validate(today, true), Err(PortalError::Share));
        s.expires_on = today;
        s.purpose = SharePurpose::Upload;
        s.validate(today, false).unwrap();
    }

    #[test]
    fn a_proposal_is_limited_and_explicit() {
        let mut p = Proposal {
            description: "Execução da calçada".into(),
            days: 10,
            amount: None,
        };
        p.validate().unwrap();
        p.amount = Some("0".parse().unwrap());
        assert_eq!(p.validate(), Err(PortalError::Proposal));
        p.amount = Some("10".parse().unwrap());
        p.days = 0;
        assert_eq!(p.validate(), Err(PortalError::Proposal));
    }
}
