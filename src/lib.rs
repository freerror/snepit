//! Offline vault and application data, independent of a terminal or event loop.
#[cfg(any(feature = "desktop", feature = "tui"))]
pub mod appearance;
pub mod capture;
mod clock;
pub mod model;
pub mod template;
#[cfg(any(feature = "desktop", feature = "tui"))]
pub mod revision_labels;
pub mod query;
mod store;
pub use store::{HistoryJob, PreparedHistory, Revision, SnippetRecovery, Vault};
