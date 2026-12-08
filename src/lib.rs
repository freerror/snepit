//! Offline vault and application data, independent of a terminal or event loop.
#[cfg(any(feature = "desktop", feature = "tui"))]
pub mod appearance;
pub mod capture;
#[cfg(any(feature = "desktop", all(windows, feature = "tui")))]
pub fn local_vault_path(local_app_data: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    let base = local_app_data.filter(|p| p.is_absolute());
    #[cfg(windows)]
    let base = base
        .or_else(|| known_folders::get_known_folder_path(known_folders::KnownFolder::LocalAppData));
    Some(base?.join("Snepit").join("vault.git"))
}
mod clock;
pub mod model;
pub mod query;
#[cfg(any(feature = "desktop", feature = "tui"))]
pub mod revision_labels;
mod store;
#[cfg(any(feature = "server", feature = "sync-client"))]
pub mod sync_wire;
#[cfg(feature = "sync-client")]
pub use store::sync::{SyncSession, SyncUpdate};
pub mod template;
pub use store::{HistoryJob, MergeConflict, MergeReview, PreparedHistory, RecoveredSnippets, Revision, SnippetRecovery, Vault};
