//! Offline vault and application data, independent of a terminal or event loop.
pub mod model;
pub mod query;
mod store;
pub use store::{HistoryJob, PreparedHistory, Revision, SnippetRecovery, Vault};
