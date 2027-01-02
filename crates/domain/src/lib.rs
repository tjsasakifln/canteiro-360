//! Tipos e invariantes puros compartilháveis com o navegador.
//! A persistência converte explicitamente estes tipos, sem acoplar o domínio ao SQL.
#![forbid(unsafe_code)]

mod values;

pub mod access;
pub mod calendar;
pub mod decimal;
pub mod temporal;
pub mod units;

pub use values::{
    ActorId, CivilDate, EntityId, EntityVersion, InvalidValue, OperationId, TenantId, UtcInstant,
};

pub mod documents;
pub mod obligations;
pub mod parties;
pub mod portal;
pub mod portfolio;
pub mod project_control;
pub mod project_schedule;
pub mod projects;
pub mod reports;

pub mod budget_csv;
pub mod budget_lifecycle;
pub mod budget_xlsx;
pub mod budgets;
pub mod catalog_csv;
pub mod catalogs;
pub mod compositions;
pub mod contract_closure;
pub mod contract_start;
pub mod contracts;
pub mod execution_planning;
pub mod notifications;
pub mod quotes;

pub mod work_diary;

pub mod execution_pause;
pub mod finance;
pub mod formal_amendments;
pub mod implantation;
pub mod integrations;
pub mod maintenance;
pub mod measurement_adjustment;
pub mod measurement_calculation;
pub mod measurement_finalization;
pub mod measurement_records;
pub mod measurement_review;
pub mod measurement_suppression;
pub mod pre_amendments;
pub mod work_quality;
pub mod work_reception;
