//! Contratos públicos. Nunca incluir credenciais nem entidades internas.
pub mod calculations;
mod error;
pub mod forms;

pub use error::{ErrorCode, ErrorField, PublicError, WriteOutcome};

use serde::{Deserialize, Serialize};

/// Liveness do processo; não representa prontidão do produto ou do banco.
#[derive(Debug, Serialize, Deserialize)]
pub struct Liveness {
    pub status: ProcessStatus,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessStatus {
    Running,
}
pub mod access;
pub mod auth;
pub mod budgets;
pub mod catalogs;
pub mod compositions;
pub mod contracts;
pub mod documents;
pub mod field_diary;
pub mod history;
pub mod inbox;
pub mod organizations;
pub mod parties;
pub mod portfolio;
pub mod projects;
pub mod quality;
pub mod quotations;
pub mod technical;
