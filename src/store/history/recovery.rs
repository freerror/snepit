use super::{Activity, SnippetHistory, Vault, read_snapshot};
use crate::model::{Id, Snippet};
use anyhow::{Context, Result, ensure};
use git2::Oid;

/// A recovery preview bound to the vault revision the user is confirming.
pub struct SnippetRecovery {
    head: Oid,
    id: Id,
    item: Snippet,
    needs_unfiled: bool,
}

impl SnippetRecovery {
    pub fn title(&self) -> &str {
        &self.item.title
    }

    pub fn needs_unfiled(&self) -> bool {
        self.needs_unfiled
    }
}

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

    pub fn prepare_snippet_recovery(&self, id: Id) -> Result<SnippetRecovery> {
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
        let missing = item.project.filter(|p| !live.projects.contains_key(p));
        if let Some(project) = missing {
            ensure!(
                !self.catalog_contains_project(project)?,
                "Recover the missing project first (w then R)"
            );
        }
        Ok(SnippetRecovery {
            head: self.head.context("No committed revision")?,
            id,
            item,
            needs_unfiled: missing.is_some(),
        })
    }

    /// Recover in the original project without consenting to reassignment.
    pub fn recover_snippet(&mut self, id: Id) -> Result<()> {
        let plan = self.prepare_snippet_recovery(id)?;
        ensure!(
            !plan.needs_unfiled,
            "Recovery to Unfiled requires confirmation"
        );
        self.apply_snippet_recovery(&plan)?;
        Ok(())
    }

    pub fn apply_snippet_recovery(&mut self, plan: &SnippetRecovery) -> Result<Id> {
        ensure!(
            Some(plan.head) == self.head,
            "Vault changed; select the deleted snippet again"
        );
        let mut item = plan.item.clone();
        if plan.needs_unfiled {
            item.project = None;
        }
        let mut next = self.collection().clone();
        next.snippets.insert(plan.id, item);
        self.save_edit(next, Some(plan.id))?;
        Ok(plan.id)
    }
}
