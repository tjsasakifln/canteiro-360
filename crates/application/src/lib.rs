//! Casos de uso e autenticação. Identidade não substitui autorização de obra.
pub mod auth;
pub mod files;
pub mod jobs;
pub mod organization_resources;
use canteiro_contracts::{Liveness, ProcessStatus};
/// Cópia segura de PDF (pacote `canteiro-pdf`), mantida com o nome usado pelos testes.
pub use canteiro_pdf::copy as pdf_copy;
pub use canteiro_pdf::sandbox as pdf_sandbox;

/// Resposta deliberadamente mínima, sem ambiente, credenciais ou infraestrutura.
pub fn liveness() -> Liveness {
    Liveness {
        status: ProcessStatus::Running,
    }
}
