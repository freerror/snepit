use super::{Vault, read_snapshot};
use crate::model::{DeletedProject, Id};
use anyhow::{Context, Result, ensure};
use git2::Oid;

/// Snippets reinstated with the subtree in the successful recovery revision.
#[derive(Debug, Default)]
pub struct RecoveredSnippets {
    pub active: usize,
    pub archived: usize,
}

impl Vault {
    pub fn deleted_projects(&self) -> impl Iterator<Item = (Id, &str)> {
        self.collection()
            .deleted_projects
            .iter()
            .map(|(&id, entry)| (id, entry.path.as_str()))
    }

    // The catalog lists only subtree roots; their descendants are in the encrypted snapshots.
    pub(super) fn catalog_contains_project(&self, project: Id) -> Result<bool> {
        let catalog = &self.collection().deleted_projects;
        if catalog.contains_key(&project) {
            return Ok(true);
        }
        for (&root, entry) in catalog {
            let commit = self.repo.find_commit(Oid::from_str(&entry.revision)?)?;
            let old = read_snapshot(&self.repo, &self.secret, &commit)?;
            if old.collection.within(Some(project), root) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Cascade project deletion to its descendants and their snippets in one revision.
    pub fn delete_project(&mut self, id: Id) -> Result<()> {
        let (projects, snippets) = self.collection().subtree(id)?;
        let entry = DeletedProject {
            path: self.collection().project_path(id),
            revision: self.head.context("No committed revision")?.to_string(),
        };
        let mut next = self.collection().clone();
        next.deleted_projects.insert(id, entry);
        for id in projects {
            next.projects.remove(&id);
        }
        for id in snippets {
            next.snippets.remove(&id);
        }
        self.save_edit(next, None)
    }

    /// Merge only the selected subtree from its last live snapshot, never reset the branch.
    pub fn recover_project(&mut self, id: Id) -> Result<RecoveredSnippets> {
        let entry = self
            .collection()
            .deleted_projects
            .get(&id)
            .context("No such deleted project")?;
        let mut old = {
            let commit = self.repo.find_commit(Oid::from_str(&entry.revision)?)?;
            read_snapshot(&self.repo, &self.secret, &commit)?.collection
        };
        let (projects, snippets) = old.subtree(id)?;
        let mut next = self.collection().clone();
        ensure!(
            projects
                .iter()
                .chain(&snippets)
                .all(|key| !next.projects.contains_key(key) && !next.snippets.contains_key(key)),
            "Cannot recover over an existing item"
        );
        ensure!(
            old.projects[&id]
                .parent
                .is_none_or(|parent| next.projects.contains_key(&parent)),
            "Recover the missing parent project first"
        );
        for key in projects {
            next.projects
                .insert(key, old.projects.remove(&key).unwrap());
        }
        let mut restored = RecoveredSnippets::default();
        for key in snippets {
            let item = old.snippets.remove(&key).unwrap();
            if item.archived {
                restored.archived += 1;
            } else {
                restored.active += 1;
            }
            next.snippets.insert(key, item);
        }
        next.deleted_projects.remove(&id);
        // This is restoration, not new capture: preserve archived items and their parents.
        self.save_edit(next, None)?;
        Ok(restored)
    }
}
