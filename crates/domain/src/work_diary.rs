//! Registro de campo. Cada alteração gera uma revisão imutável no servidor.
pub mod jpeg;

use crate::{CivilDate, EntityId, EntityVersion, decimal::ExactDecimal};
use serde::{Deserialize, Serialize};

pub const MAX_PHOTOS: usize = 20;
pub const FIELD_LIMIT: usize = 4_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiaryState {
    Draft,
    Confirmed,
}

impl DiaryState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Confirmed => "confirmed",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Rascunho",
            Self::Confirmed => "Confirmado",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiaryAction {
    Create,
    Save,
    Attach,
    Detach,
    Confirm,
    Revise,
}

impl DiaryAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Save => "save",
            Self::Attach => "attach",
            Self::Detach => "detach",
            Self::Confirm => "confirm",
            Self::Revise => "revise",
        }
    }

    pub fn resulting_state(self, prior: Option<DiaryState>) -> Result<DiaryState, DiaryError> {
        match (self, prior) {
            (Self::Create, None)
            | (Self::Save | Self::Attach | Self::Detach, Some(DiaryState::Draft))
            | (Self::Revise, Some(DiaryState::Confirmed)) => Ok(DiaryState::Draft),
            (Self::Confirm, Some(DiaryState::Draft)) => Ok(DiaryState::Confirmed),
            _ => Err(DiaryError::State),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum DiaryError {
    #[error(
        "Um diário confirmado só pode ser alterado abrindo uma revisão justificada. Confira a versão e o estado."
    )]
    State,
    #[error("Confira os textos do diário e os limites de cada campo.")]
    Text,
    #[error(
        "Para confirmar, informe responsável e descreva o que ocorreu no dia, inclusive se não houve execução."
    )]
    Incomplete,
    #[error(
        "Informe legenda, local e data de captura da foto. Use os códigos do grupo ou serviço, se aplicáveis."
    )]
    PhotoDetails,
    #[error("Esta foto já está vinculada à revisão ou o limite de 20 fotos foi atingido.")]
    PhotoLimit,
    #[error("A foto não pertence a esta revisão do diário.")]
    PhotoUnavailable,
}

fn text(value: &str, max: usize, multiline: bool) -> Option<String> {
    let value = value.replace("\r\n", "\n");
    let value = value.trim();
    (value.chars().count() <= max
        && !value.chars().any(|c| {
            (c.is_control() && !(multiline && matches!(c, '\n' | '\t')))
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        }))
    .then(|| value.to_owned())
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiaryInput {
    pub responsible: String,
    pub crews: String,
    pub services: String,
    pub conditions: String,
    pub impediments: String,
}

impl DiaryInput {
    pub fn validated(&self) -> Result<Self, DiaryError> {
        let line = |value: &str| text(value, 180, false).ok_or(DiaryError::Text);
        let area = |value: &str| text(value, FIELD_LIMIT, true).ok_or(DiaryError::Text);
        Ok(Self {
            responsible: line(&self.responsible)?,
            crews: area(&self.crews)?,
            services: area(&self.services)?,
            conditions: area(&self.conditions)?,
            impediments: area(&self.impediments)?,
        })
    }

    pub fn ready_to_confirm(&self) -> Result<(), DiaryError> {
        if self.responsible.is_empty()
            || (self.crews.is_empty()
                && self.services.is_empty()
                && self.conditions.is_empty()
                && self.impediments.is_empty())
        {
            return Err(DiaryError::Incomplete);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationOrigin {
    Exif,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoCoordinates {
    pub latitude: ExactDecimal,
    pub longitude: ExactDecimal,
    pub origin: LocationOrigin,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoDetails {
    pub caption: String,
    pub place: String,
    pub captured_on: CivilDate,
    pub group: String,
    pub service_id: String,
}

impl PhotoDetails {
    pub fn validated(&self) -> Result<Self, DiaryError> {
        let line = |value: &str, max| text(value, max, false).ok_or(DiaryError::PhotoDetails);
        let caption = line(&self.caption, 500)?;
        let place = line(&self.place, 180)?;
        if caption.is_empty() || place.is_empty() {
            return Err(DiaryError::PhotoDetails);
        }
        Ok(Self {
            caption,
            place,
            captured_on: self.captured_on,
            group: line(&self.group, 250)?,
            service_id: line(&self.service_id, 120)?,
        })
    }
}

/// A origem, o hash e as coordenadas são obtidos do original verificado.
/// Comandos HTTP não aceitam esta estrutura como entrada de gravação.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiaryPhoto {
    pub document_id: EntityId,
    pub document_version: EntityVersion,
    pub file_name: String,
    pub sha256: String,
    pub details: PhotoDetails,
    pub coordinates: Option<PhotoCoordinates>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiaryBody {
    pub input: DiaryInput,
    pub photos: Vec<DiaryPhoto>,
}

impl DiaryBody {
    pub fn attach(&mut self, photo: DiaryPhoto) -> Result<(), DiaryError> {
        if self.photos.len() >= MAX_PHOTOS
            || self.photos.iter().any(|attached| {
                attached.document_id == photo.document_id || attached.sha256 == photo.sha256
            })
        {
            return Err(DiaryError::PhotoLimit);
        }
        self.photos.push(photo);
        Ok(())
    }

    pub fn detach(&mut self, document: EntityId) -> Result<(), DiaryError> {
        let index = self
            .photos
            .iter()
            .position(|photo| photo.document_id == document)
            .ok_or(DiaryError::PhotoUnavailable)?;
        self.photos.remove(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_day_has_no_in_place_changes() {
        assert_eq!(
            DiaryAction::Create.resulting_state(None),
            Ok(DiaryState::Draft)
        );
        assert_eq!(
            DiaryAction::Confirm.resulting_state(Some(DiaryState::Draft)),
            Ok(DiaryState::Confirmed)
        );
        for action in [
            DiaryAction::Save,
            DiaryAction::Attach,
            DiaryAction::Detach,
            DiaryAction::Confirm,
        ] {
            assert_eq!(
                action.resulting_state(Some(DiaryState::Confirmed)),
                Err(DiaryError::State)
            );
        }
        assert_eq!(
            DiaryAction::Revise.resulting_state(Some(DiaryState::Confirmed)),
            Ok(DiaryState::Draft)
        );
    }

    #[test]
    fn recording_no_execution_is_valid_but_empty_day_is_not_confirmable() {
        let mut input = DiaryInput {
            responsible: "  Fiscal de ensaio  ".into(),
            ..DiaryInput::default()
        }
        .validated()
        .unwrap();
        assert_eq!(input.responsible, "Fiscal de ensaio");
        assert_eq!(input.ready_to_confirm(), Err(DiaryError::Incomplete));
        input.conditions = "Sem execução.\r\nAcesso impedido pela chuva.".into();
        let input = input.validated().unwrap();
        assert!(input.ready_to_confirm().is_ok());
        assert!(!input.conditions.contains('\r'));
    }
}
