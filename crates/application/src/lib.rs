//! Casos de uso e autenticação. Identidade não substitui autorização de obra.
pub mod auth;
pub mod files;
pub mod jobs;
pub mod organization_resources;
pub mod pdf_copy;
use canteiro_contracts::{Liveness, ProcessStatus};

/// Resposta deliberadamente mínima, sem ambiente, credenciais ou infraestrutura.
pub fn liveness() -> Liveness {
    Liveness {
        status: ProcessStatus::Running,
    }
}
