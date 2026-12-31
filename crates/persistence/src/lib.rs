//! PostgreSQL transacional. Nenhum pool ou executor bruto atravessa esta fronteira.
//! O chamador fornece contexto já autorizado no servidor; isto não autentica usuários.
pub mod access;
pub mod auth;
pub mod budget_reviews;
pub mod budget_revisions;
pub mod budget_sheets;
pub mod budgets;
pub mod catalogs;
pub mod compositions;
pub mod contract_pauses;
pub mod contract_schedules;
pub mod contract_services;
pub mod contract_stages;
pub mod contract_start_orders;
pub mod contracts;
pub mod documents;
mod error;
pub mod field_diaries;
pub mod history;
pub mod inbox;
pub mod measurements;
mod migration;
pub mod organizations;
pub mod parties;
mod pool;
pub mod portfolio;
pub mod projects;
pub mod quality;
pub mod quotations;
mod settings;
pub mod technical;
mod unit_of_work;

pub use error::{PersistenceError, PersistenceErrorKind};
pub use migration::{
    MIGRATOR, MunicipalityLoad, PartyKeyAccount, PartyKeyUsage, load_municipalities, migrate,
    migration_blockers, parse_municipalities, party_key_usage,
};
pub use pool::Database;
pub use settings::{
    DatabaseEnvironment, DatabaseSettings, InvalidDatabaseSettings, TransactionLimits,
};
pub use unit_of_work::{Committed, NewUnit, TransactionContext, UnitOfWork, UnitRecord};

#[cfg(test)]
mod database_tests;
