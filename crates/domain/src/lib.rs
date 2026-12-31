//! Tipos e invariantes puros compartilháveis com o navegador.
//! A persistência converte explicitamente estes tipos, sem acoplar o domínio ao SQL.
#![forbid(unsafe_code)]

mod values;

pub mod access;
pub mod budget;
pub mod budget_review;
pub mod budget_revision;
pub mod calendar;
pub mod catalog;
pub mod composition;
pub mod concurrency;
pub mod contract;
pub mod contract_schedule;
pub mod contract_services;
pub mod decimal;
pub mod documents;
pub mod field_diary;
pub mod global_price;
pub mod measurement;
pub mod notifications;
pub mod parties;
pub mod pause;
pub mod portfolio;
pub mod projects;
pub mod quality;
pub mod quotation;
pub mod start_order;
pub mod technical;
pub mod units;

pub use values::{
    ActorId, CivilDate, EntityId, EntityVersion, InvalidValue, OperationId, TenantId, UtcInstant,
};
