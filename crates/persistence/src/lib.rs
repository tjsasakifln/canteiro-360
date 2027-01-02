//! PostgreSQL transacional. Nenhum pool ou executor bruto atravessa esta fronteira.
//! O chamador fornece contexto já autorizado no servidor; isto não autentica usuários.
pub mod access;
pub mod auth;
pub mod authority_history;
mod error;
mod migration;
pub mod organizations;
mod pool;
pub mod reliability;
pub mod reliability_outbox;
mod settings;
mod unit_of_work;

pub use error::{PersistenceError, PersistenceErrorKind};
pub use migration::{MIGRATOR, migrate};
pub use pool::Database;
pub use settings::{
    DatabaseEnvironment, DatabaseSettings, InvalidDatabaseSettings, TransactionLimits,
};
pub use unit_of_work::{Committed, NewUnit, TransactionContext, UnitOfWork, UnitRecord};

#[cfg(test)]
mod database_tests;

pub mod documents;
pub mod parties;
pub mod portal;
pub mod portfolio;
pub mod reports;

pub mod projects;

pub mod obligations;

pub mod notifications;

pub mod budget_imports;
pub mod budgets;
pub mod catalogs;
pub mod commercial;
pub mod compositions;
pub mod contract_start;
pub mod execution_planning;

pub mod work_diary;

pub mod authorized_requests;
pub mod contract_closure;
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
pub mod project_control;
pub mod project_schedule;
pub mod work_quality;
pub mod work_receptions;
