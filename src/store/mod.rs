use crate::model::{Collection, Id, Snippet};
use anyhow::{Context, Result, ensure};
use git2::{ErrorCode, Oid, Repository, RepositoryInitOptions, Signature};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use zeroize::Zeroizing;

mod sql;
#[cfg(test)]
mod tests;
mod undo;
use undo::SessionHistory;

const BRANCH: &str = "refs/heads/vault";
const BLOB: &str = "vault.db";

#[derive(Default, Serialize, Deserialize)]
struct Snapshot {
    collection: Collection,
    // Bind the plaintext Git parent pointer to the encrypted snapshot. Git's
    // object hashes then bind the rest of the chain without exposing item IDs.
    parent: Option<String>,
    // Indexed in the same order as the first-parent chain, oldest first. Keeping
    // the activity index encrypted allows listing without opening every database.
    activity: Vec<BTreeMap<Id, Activity>>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Activity {
    Captured,
    Updated,
    Archived,
    Unarchived,
    Deleted,
    Restored,
}

impl Activity {
    fn label(self) -> &'static str {
        match self {
            Self::Captured => "Captured",
            Self::Updated => "Updated",
            Self::Archived => "Archived",
            Self::Unarchived => "Unarchived",
            Self::Deleted => "Deleted",
            Self::Restored => "Restored version",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Revision {
    commit: Oid,
    snippet: Id,
    pub timestamp: i64,
    pub action: &'static str,
}

impl Revision {
    pub fn hash(&self) -> String {
        self.commit.to_string()
    }
}

pub struct Vault {
    repo: Repository,
    secret: Zeroizing<String>,
    head: Option<Oid>,
    snapshot: Snapshot,
    session: SessionHistory,
}

impl Vault {
    pub fn init(path: &Path, secret: Zeroizing<String>) -> Result<Self> {
        ensure!(
            secret.chars().count() >= 12,
            "Choose a strong passphrase of at least 12 characters"
        );
        DirBuilder::new()
            .mode(0o700)
            .create(path)
            .context("The vault destination must be a new directory")?;
        let mut options = RepositoryInitOptions::new();
        options
            .bare(true)
            .no_reinit(true)
            .initial_head("vault")
            .external_template(false);
        let repo = Repository::init_opts(path, &options)?;
        // Only the generated bare repository is configured, never the user's Git setup.
        repo.config()?.set_bool("core.fsyncObjectFiles", true)?;
        let mut vault = Self {
            repo,
            secret,
            head: None,
            snapshot: Snapshot::default(),
            session: SessionHistory::default(),
        };
        let collection = Collection::default();
        vault.save(collection, None)?;
        Ok(vault)
    }

    pub fn open(path: &Path, secret: Zeroizing<String>) -> Result<Self> {
        let metadata =
            fs::symlink_metadata(path).context("Vault not found (run snepit init first)")?;
        ensure!(
            metadata.is_dir() && metadata.mode() & 0o077 == 0,
            "Use a private vault directory (chmod 700)"
        );
        let repo = Repository::open_bare(path).context("Not a snepit bare Git vault")?;
        let head = branch_tip(&repo)?.context("Vault has no committed snapshot")?;
        let snapshot = read_commit(&repo, &secret, head)?;
        snapshot.collection.validate()?;
        Ok(Self {
            repo,
            secret,
            head: Some(head),
            snapshot,
            session: SessionHistory::default(),
        })
    }

    pub fn collection(&self) -> &Collection {
        &self.snapshot.collection
    }

    /// Apply a validated mutation and publish it atomically, or keep the old state.
    pub fn update(&mut self, change: impl FnOnce(&mut Collection) -> Result<()>) -> Result<()> {
        let mut next = self.collection().clone();
        change(&mut next)?;
        if &next == self.collection() {
            return Ok(());
        }
        self.save_edit(next, None)
    }

    pub fn history(&self, snippet: Id) -> Result<Vec<Revision>> {
        let mut cursor = self.head;
        let mut list = Vec::new();
        for changes in self.snapshot.activity.iter().rev() {
            let hash = cursor.context("Vault activity does not match its Git history")?;
            let commit = self.repo.find_commit(hash)?;
            ensure!(
                commit.parent_count() <= 1,
                "Unexpected merge in offline vault history"
            );
            if let Some(activity) = changes.get(&snippet) {
                list.push(Revision {
                    commit: hash,
                    snippet,
                    timestamp: commit.time().seconds(),
                    action: activity.label(),
                });
            }
            cursor = commit.parent_ids().next();
        }
        ensure!(
            cursor.is_none(),
            "Vault activity does not match its Git history"
        );
        Ok(list)
    }

    pub fn version(&self, revision: &Revision) -> Result<Snippet> {
        read_commit(&self.repo, &self.secret, revision.commit)?
            .collection
            .snippets
            .remove(&revision.snippet)
            .context("This revision has no snippet contents")
    }

    pub fn restore_body(&mut self, revision: &Revision) -> Result<()> {
        let body = self.version(revision)?.body;
        let mut next = self.collection().clone();
        let current = next
            .snippets
            .get_mut(&revision.snippet)
            .context("Snippet no longer exists")?;
        current.body = body;
        self.save_edit(next, Some(revision.snippet))
    }

    fn save(&mut self, mut collection: Collection, restored: Option<Id>) -> Result<()> {
        collection.validate()?;
        let signer = Signature::now("snepit", "vault@localhost")?;
        let mut activity = self.snapshot.activity.clone();
        activity.push(changes(self.collection(), &collection, restored));
        collection.stamp(self.collection(), signer.when().seconds());
        let next = Snapshot {
            collection,
            parent: parent_hash(self.head),
            activity,
        };
        let mut tx = self.repo.transaction()?;
        tx.lock_ref(BRANCH)
            .context("Could not lock vault for writing")?;
        ensure!(
            branch_tip(&self.repo)? == self.head,
            "Vault changed on disk; reopen it before saving to avoid overwriting changes"
        );
        let bytes = sql::seal(self.repo.path(), &self.secret, &next)?;
        let id = write_commit(&self.repo, self.head, &bytes, &signer)?;
        tx.set_target(BRANCH, id, Some(&signer), "Save vault revision")?;
        tx.commit()?;
        self.head = Some(id);
        self.snapshot = next;
        Ok(())
    }
}

fn branch_tip(repo: &Repository) -> Result<Option<Oid>> {
    match repo.find_reference(BRANCH) {
        Ok(reference) => Ok(Some(
            reference
                .target()
                .context("Vault branch must be a direct reference")?,
        )),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn write_commit(
    repo: &Repository,
    head: Option<Oid>,
    bytes: &[u8],
    signer: &Signature<'_>,
) -> Result<Oid> {
    let blob = repo.blob(bytes)?;
    let mut tree = repo.treebuilder(None)?;
    tree.insert(BLOB, blob, 0o100644)?;
    let tree = repo.find_tree(tree.write()?)?;
    let parent = head.map(|id| repo.find_commit(id)).transpose()?;
    let parents: Vec<_> = parent.iter().collect();
    Ok(repo.commit(None, signer, signer, "Save vault revision", &tree, &parents)?)
}

fn parent_hash(parent: Option<Oid>) -> Option<String> {
    parent.map(|id| id.to_string())
}

fn read_commit(repo: &Repository, secret: &str, id: Oid) -> Result<Snapshot> {
    let commit = repo.find_commit(id)?;
    ensure!(
        commit.parent_count() <= 1,
        "Unexpected merge in offline vault history"
    );
    let tree = commit.tree()?;
    ensure!(tree.len() == 1, "Invalid vault snapshot tree");
    let entry = tree.get_name(BLOB).context("Encrypted snapshot missing")?;
    let blob = repo.find_blob(entry.id())?;
    let snapshot = sql::unseal(repo.path(), secret, blob.content())?;
    ensure!(
        snapshot.parent == parent_hash(commit.parent_ids().next()),
        "Encrypted snapshot does not match its Git parent"
    );
    Ok(snapshot)
}

fn changes(old: &Collection, next: &Collection, restored: Option<Id>) -> BTreeMap<Id, Activity> {
    let mut activity = BTreeMap::new();
    for (id, item) in &next.snippets {
        let event = match old.snippets.get(id) {
            _ if restored == Some(*id) => Activity::Restored,
            None => Activity::Captured,
            Some(previous) if previous == item => continue,
            Some(previous) if !previous.archived && item.archived => Activity::Archived,
            Some(previous) if previous.archived && !item.archived => Activity::Unarchived,
            Some(_) => Activity::Updated,
        };
        activity.insert(*id, event);
    }
    for id in old
        .snippets
        .keys()
        .filter(|id| !next.snippets.contains_key(id))
    {
        activity.insert(*id, Activity::Deleted);
    }
    activity
}
