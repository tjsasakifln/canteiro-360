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
pub mod organizations;
pub mod reliability;

pub mod documents;
pub mod obligations;
pub mod parties;
pub mod portal;
pub mod portfolio;
pub mod project_control;
pub mod project_schedule;
pub mod projects;
pub mod reports;

pub mod notifications;

pub mod estimating;

pub mod commercial;
pub mod contract_closure;
pub mod contract_start;
pub mod execution_planning;

pub mod work_diary;

pub mod authorized_requests;
pub mod execution_pause;
pub mod finance;
pub mod formal_amendments;
pub mod implantation;
pub mod integrations;
pub mod maintenance;
pub mod measurement_adjustment;
pub mod measurement_book;
pub mod measurement_finalization;
pub mod measurement_records;
pub mod measurement_review;
pub mod measurement_workbench;
pub mod pre_amendments;
pub mod work_quality;
pub mod work_receptions;
