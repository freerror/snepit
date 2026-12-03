use super::{Activity, SnippetHistory, Vault, read_snapshot};
use crate::model::Id;
use anyhow::{Context, Result, ensure};
use git2::Oid;

impl SnippetHistory {
    fn deletion(&self) -> Option<&str> {
        let entry = self.entries.last()?;
        matches!(entry.activity, Activity::Deleted).then_some(entry.hash.as_str())
    }
}

impl Vault {
    /// `None` means the encrypted history index still needs to be loaded.
    pub fn cached_deleted_snippets(&self) -> Option<impl Iterator<Item = (Id, &str)>> {
        Some(
            self.index
                .get()?
                .snippets
                .iter()
                .filter_map(|(&id, history)| {
                    history.deletion().map(|_| (id, history.title.as_str()))
                }),
        )
    }

    /// Append the selected snippet from the snapshot immediately before its latest deletion.
    pub fn recover_snippet(&mut self, id: Id) -> Result<()> {
        let live = self.collection();
        ensure!(
            !live.snippets.contains_key(&id) && !live.projects.contains_key(&id),
            "Cannot recover over an existing item"
        );
        let hash = self
            .history_index()?
            .snippets
            .get(&id)
            .and_then(SnippetHistory::deletion)
            .context("No such deleted snippet")?;
        let item = {
            let parent = self.repo.find_commit(Oid::from_str(hash)?)?.parent(0)?;
            read_snapshot(&self.repo, &self.secret, &parent)?
                .collection
                .snippets
                .remove(&id)
                .context("Snippet missing from the revision before deletion")?
        };
        ensure!(
            item.project
                .is_none_or(|project| live.projects.contains_key(&project)),
            "Recover the missing project first (w then R)"
        );
        let mut next = live.clone();
        next.snippets.insert(id, item);
        self.save_edit(next, Some(id))
    }
}
