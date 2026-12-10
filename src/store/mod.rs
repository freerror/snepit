use crate::model::{Collection, Id, ItemTarget, Snippet};
use anyhow::{Context, Result, ensure};
use git2::{Commit, ErrorCode, Oid, Repository, RepositoryInitOptions, Signature};
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, fs::File, path::Path};
use zeroize::Zeroizing;

mod export;
mod history;
mod merge;
pub use merge::{MergeConflict, MergeReview};
mod platform;
mod projects;
pub use projects::RecoveredSnippets;
#[cfg(all(test, any(target_os = "linux", windows)))]
mod regressions;
mod sql;
#[cfg(feature = "sync-client")]
pub(crate) mod sync;
#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests;
mod undo;
use history::{ActivityMap, Index, changes};
pub use history::{HistoryJob, PreparedHistory, Revision, SnippetRecovery};
use undo::SessionHistory;

const BRANCH: &str = "refs/heads/vault";
const BLOB: &str = "vault.db";

#[derive(Default, Serialize, Deserialize)]
struct Snapshot<C = Collection, A = ActivityMap> {
    collection: C,
    // Bind the plaintext Git parent pointer to the encrypted snapshot. Git's
    // object hashes then bind the rest of the chain without exposing item IDs.
    parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    merged_parent: Option<String>,
    activity: A,
    // Older clients see the same `Added` activity for captures and imported copies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    captured_additions: Option<bool>,
}

pub struct Vault {
    repo: Repository,
    secret: Zeroizing<String>,
    head: Option<Oid>,
    snapshot: Snapshot,
    index: OnceCell<Index>,
    session: SessionHistory,
    _lock: File,
}

impl Vault {
    pub fn init(path: &Path, secret: Zeroizing<String>) -> Result<Self> {
        Self::init_from(path, secret, Collection::default())
    }

    /// Publish a validated collection as a fresh root, retaining its modification times.
    pub fn init_from(
        path: &Path,
        secret: Zeroizing<String>,
        collection: Collection,
    ) -> Result<Self> {
        ensure!(
            collection.deleted_projects.is_empty(),
            "A new vault cannot reference recovery history"
        );
        Self::init_with(path, secret, || Ok(collection))
    }

    /// Authenticate just the branch tip, without locking or staging files in the source.
    pub fn read_tip_collection<T: serde::de::DeserializeOwned>(
        path: &Path,
        secret: &str,
        staging: &Path,
    ) -> Result<T> {
        let repo = Repository::open_bare(path)?;
        let tip = branch_tip(&repo)?.context("Vault has no committed snapshot")?;
        let snapshot: Snapshot<T, serde::de::IgnoredAny> =
            read_snapshot_in(&repo, secret, &repo.find_commit(tip)?, staging)?;
        Ok(snapshot.collection)
    }

    fn init_with(
        path: &Path,
        secret: Zeroizing<String>,
        initial_collection: impl FnOnce() -> Result<Collection>,
    ) -> Result<Self> {
        ensure!(
            secret.chars().count() >= 12,
            "Choose a strong passphrase of at least 12 characters"
        );
        let staging = platform::stage(path)?;
        let lock = platform::lock(staging.path())?;
        let mut options = RepositoryInitOptions::new();
        options
            .bare(true)
            .no_reinit(true)
            .initial_head("vault")
            .external_template(false);
        let repo = Repository::init_opts(staging.path(), &options)?;
        // Only the generated bare repository is configured, never the user's Git setup.
        repo.config()?.set_bool("core.fsyncObjectFiles", true)?;
        let mut vault = Self {
            repo,
            secret,
            head: None,
            snapshot: Snapshot::default(),
            index: OnceCell::from(Index::default()),
            session: SessionHistory::default(),
            _lock: lock,
        };
        vault.save(initial_collection()?, None, None)?;
        #[cfg(windows)]
        {
            // Windows cannot move a directory containing an exclusively open file.
            // Close all staging handles before publishing; reopen under the session lock.
            let secret = vault.secret.clone();
            drop(vault);
            platform::publish(staging, path)?;
            Self::open(path, secret).context("Vault created but could not be reopened")
        }
        #[cfg(not(windows))]
        {
            platform::publish(staging, path)?;
            vault.repo = Repository::open_bare(path)?;
            Ok(vault)
        }
    }

    pub fn open(path: &Path, secret: Zeroizing<String>) -> Result<Self> {
        let lock = platform::lock(path)?;
        let repo = Repository::open_bare(path).context("Not a snepit bare Git vault")?;
        let head = branch_tip(&repo)?.context("Vault has no committed snapshot")?;
        let snapshot = read_snapshot(&repo, &secret, &repo.find_commit(head)?)?;
        snapshot.collection.validate()?;
        Ok(Self {
            repo,
            secret,
            head: Some(head),
            snapshot,
            index: OnceCell::new(),
            session: SessionHistory::default(),
            _lock: lock,
        })
    }

    /// Identity of the in-memory snapshot, without reading the repository.
    pub(crate) fn snapshot_id(&self) -> Option<Oid> {
        self.head
    }

    pub fn collection(&self) -> &Collection {
        &self.snapshot.collection
    }

    /// Apply a validated mutation and publish it atomically, or keep the old state.
    pub fn update<T>(&mut self, change: impl FnOnce(&mut Collection) -> Result<T>) -> Result<T> {
        let mut next = self.collection().clone();
        let result = change(&mut next)?;
        if &next == self.collection() {
            return Ok(result);
        }
        let current = self.collection();
        ensure!(
            current
                .projects
                .keys()
                .all(|id| next.projects.contains_key(id))
                && current.deleted_projects == next.deleted_projects,
            "Use Vault::delete_project or Vault::recover_project to change project recovery history"
        );
        next.validate_new_destinations(current)?;
        self.save_edit(next, None)?;
        Ok(result)
    }

    /// Remove the confirmed IDs together, preserving earlier encrypted revisions.
    pub fn delete_snippets(&mut self, ids: &[Id]) -> Result<()> {
        ensure!(!ids.is_empty(), "No snippets selected");
        self.update(|data| {
            for id in ids {
                data.snippets
                    .remove(id)
                    .context("A selected snippet is missing")?;
            }
            Ok(())
        })
    }

    pub fn move_snippets(&mut self, ids: &[Id], destination: Option<Id>) -> Result<()> {
        ensure!(!ids.is_empty(), "No snippets selected");
        self.update(|data| {
            for &id in ids {
                data.move_item(ItemTarget::Snippet(id), destination)?;
            }
            Ok(())
        })
    }

    pub fn version(&self, revision: &Revision) -> Result<Snippet> {
        let commit = self.repo.find_commit(revision.commit)?;
        read_snapshot(&self.repo, &self.secret, &commit)?
            .collection
            .snippets
            .remove(&revision.snippet)
            .context("This revision has no snippet contents")
    }

    pub fn restore_body(&mut self, revision: &Revision) -> Result<()> {
        ensure!(
            !matches!(&self.collection().draft, Some(crate::model::Draft::Snippet(Some(id), _)) if *id == revision.snippet),
            "Resume or discard the affected draft before restoring content"
        );
        let body = self.version(revision)?.body;
        let mut next = self.collection().clone();
        let current = next
            .snippets
            .get_mut(&revision.snippet)
            .context("Snippet no longer exists")?;
        current.body = body;
        self.save_edit(next, Some(revision.snippet))
    }

    /// Publish the new snapshot, returning the previous collection for session undo.
    fn save(
        &mut self,
        mut collection: Collection,
        restored: Option<Id>,
        merged: Option<Oid>,
    ) -> Result<Collection> {
        collection.validate()?;
        let signer = Signature::now("snepit", "vault@localhost")?;
        let activity = changes(self.collection(), &collection, restored);
        if self.head.is_some() {
            collection.stamp(self.collection(), signer.when().seconds());
        }
        let next = Snapshot {
            collection,
            parent: parent_hash(self.head),
            merged_parent: parent_hash(merged),
            captured_additions: Some(merged.is_none()),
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
        let id = write_commit(
            &self.repo,
            self.head.into_iter().chain(merged),
            &bytes,
            &signer,
        )?;
        tx.set_target(BRANCH, id, Some(&signer), "Save vault revision")?;
        tx.commit()?;
        self.head = Some(id);
        let previous = std::mem::replace(&mut self.snapshot, next);
        if merged.is_some() {
            // A one-commit append would skip activity introduced by the second parent.
            self.index.take();
        } else if let Some(index) = self.index.get_mut()
            && index.append(id, signer.when().seconds(), &self.snapshot)
        {
            index.cache(&self.repo, &self.secret);
        }
        Ok(previous.collection)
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
    heads: impl IntoIterator<Item = Oid>,
    bytes: &[u8],
    signer: &Signature<'_>,
) -> Result<Oid> {
    let blob = repo.blob(bytes)?;
    let mut tree = repo.treebuilder(None)?;
    tree.insert(BLOB, blob, 0o100644)?;
    let tree = repo.find_tree(tree.write()?)?;
    let commits = heads
        .into_iter()
        .map(|id| repo.find_commit(id))
        .collect::<Result<Vec<_>, _>>()?;
    let parents: Vec<_> = commits.iter().collect();
    Ok(repo.commit(None, signer, signer, "Save vault revision", &tree, &parents)?)
}

fn parent_hash(parent: Option<Oid>) -> Option<String> {
    parent.map(|id| id.to_string())
}

fn read_snapshot(repo: &Repository, secret: &str, commit: &Commit<'_>) -> Result<Snapshot> {
    #[cfg(all(test, any(target_os = "linux", windows)))]
    tests::SNAPSHOT_READS.set(tests::SNAPSHOT_READS.get() + 1);
    read_snapshot_in(repo, secret, commit, repo.path())
}

fn read_snapshot_in<C: serde::de::DeserializeOwned, A: serde::de::DeserializeOwned>(
    repo: &Repository,
    secret: &str,
    commit: &Commit<'_>,
    staging: &Path,
) -> Result<Snapshot<C, A>> {
    ensure!(
        commit.parent_count() <= 2,
        "Unexpected parent count in vault history"
    );
    let tree = commit.tree()?;
    ensure!(tree.len() == 1, "Invalid vault snapshot tree");
    let entry = tree.get_name(BLOB).context("Encrypted snapshot missing")?;
    let blob = repo.find_blob(entry.id())?;
    let snapshot: Snapshot<C, A> = sql::unseal(staging, secret, blob.content())?;
    ensure!(
        snapshot.parent == parent_hash(commit.parent_ids().next())
            && snapshot.merged_parent == parent_hash(commit.parent_ids().nth(1)),
        "Encrypted snapshot does not match its Git parent"
    );
    Ok(snapshot)
}
