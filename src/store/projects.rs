use super::{Vault, read_snapshot};
use crate::model::{DeletedProject, Id};
use anyhow::{Context, Result, ensure};
use git2::Oid;

impl Vault {
    pub fn deleted_projects(&self) -> impl Iterator<Item = (Id, &str)> {
        self.collection()
            .deleted_projects
            .iter()
            .map(|(&id, entry)| (id, entry.path.as_str()))
    }

    /// Cascade project deletion to its descendants and their snippets in one revision.
    pub fn delete_project(&mut self, id: Id) -> Result<()> {
        let (projects, snippets) = self.collection().subtree(id)?;
        let entry = DeletedProject {
            path: self.collection().project_path(id),
            revision: self.head.context("No committed revision")?.to_string(),
        };
        self.update(|data| {
            data.deleted_projects.insert(id, entry);
            for id in projects {
                data.projects.remove(&id);
            }
            for id in snippets {
                data.snippets.remove(&id);
            }
            Ok(())
        })
    }

    /// Merge only the selected subtree from its last live snapshot, never reset the branch.
    pub fn recover_project(&mut self, id: Id) -> Result<()> {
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
        for key in snippets {
            next.snippets
                .insert(key, old.snippets.remove(&key).unwrap());
        }
        next.deleted_projects.remove(&id);
        // This is restoration, not new capture: preserve archived items and their parents.
        self.save_edit(next, None)
    }
}
