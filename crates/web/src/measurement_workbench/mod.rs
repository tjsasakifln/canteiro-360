#[cfg(feature = "ssr")]
mod native;
#[cfg(feature = "ssr")]
pub use native::{DRAFT_PAGE_SIZE, PageInput, page};

#[cfg(feature = "hydrate")]
mod local;
#[cfg(feature = "hydrate")]
pub(crate) use local::activate;
