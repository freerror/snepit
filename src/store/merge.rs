mod fields;
#[cfg(test)]
mod fields_tests;
#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests;
use super::{BLOB, BRANCH, Vault, branch_tip, read_snapshot, sql};
#[cfg(feature = "sync-client")]
use crate::model::Collection;
use anyhow::{Context, Result, ensure};
use fields::Fields;

#[cfg(feature = "sync-client")]
pub(super) fn agreed(base: &Collection, a: &Collection, b: &Collection) -> Result<Collection> {
    let mut fields = Fields::new(base, a, b)?;
    fields.check_structure();
    fields.agreed(base)
}

#[cfg(feature = "sync-client")]
pub(super) fn compatible(
    base: &Collection,
    keep: &Collection,
    other: &Collection,
) -> Result<(Collection, bool)> {
    let mut fields = Fields::new(base, keep, other)?;
    fields.check_structure();
    let conflict = fields.remaining() != 0;
    while fields.remaining() != 0 {
        fields.choose(false);
        fields.check_structure();
    }
    Ok((fields.collection()?, conflict))
}
pub use fields::MergeConflict;
use git2::{Oid, Repository};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const DEFERRED: &str = "snepit-merge-review.db";

enum Mode {
    Current,
    FastForward,
    Diverged(Box<Fields>),
}

/// A review is pinned to both tips. No choices change either branch before Apply.
pub struct MergeReview {
    source: Source,
    local: Oid,
    incoming: Oid,
    mode: Mode,
    resumed: bool,
    choices: Vec<(String, bool)>,
}

enum Source {
    Vault(PathBuf),
    #[cfg(feature = "sync-client")]
    Tracking,
}

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    local: String,
    incoming: String,
    choices: Vec<(String, bool)>,
}

impl MergeReview {
    pub fn summary(&self) -> &'static str {
        match self.mode {
            Mode::Current => "Already up to date",
            Mode::FastForward => "Fast-forward to the incoming revision",
            Mode::Diverged(_) => "Join both histories in a merge revision",
        }
    }
    pub fn remaining(&self) -> usize {
        match &self.mode {
            Mode::Diverged(f) => f.remaining(),
            _ => 0,
        }
    }
    pub fn current(&self) -> Option<&MergeConflict> {
        match &self.mode {
            Mode::Diverged(f) => f.current(),
            _ => None,
        }
    }
    pub fn choose(&mut self, incoming: bool) {
        if let Mode::Diverged(f) = &mut self.mode
            && let Some(conflict) = f.current()
        {
            self.choices.push((conflict.label.clone(), incoming));
            f.choose(incoming);
            f.check_structure();
        }
    }
}

impl Vault {
    pub fn prepare_merge(&self, source: &Path) -> Result<MergeReview> {
        let source = source
            .canonicalize()
            .context("Source vault directory not found")?;
        ensure!(
            source != self.repo.path().canonicalize()?,
            "Choose a different copy of this vault"
        );
        let remote = Repository::open_bare(&source).context("Source is not a bare Git vault")?;
        let incoming = branch_tip(&remote)?.context("Source has no vault branch")?;
        let local = self.head.context("Local vault is empty")?;
        ensure!(
            branch_tip(&self.repo)? == Some(local),
            "Local vault changed; reopen it before merging"
        );
        if local != incoming
            && !(self.repo.find_commit(incoming).is_ok()
                && self.repo.graph_descendant_of(local, incoming)?)
        {
            self.import_history(&remote, incoming, local)?;
        }
        self.review(Source::Vault(source), local, incoming)
    }

    #[cfg(feature = "sync-client")]
    pub fn sync_review(&self) -> Result<MergeReview> {
        let incoming = self
            .repo
            .refname_to_id(super::sync::TRACK)
            .context("No authenticated mirror revision yet")?;
        self.review(
            Source::Tracking,
            self.head.context("Empty vault")?,
            incoming,
        )
    }

    fn review(&self, source: Source, local: Oid, incoming: Oid) -> Result<MergeReview> {
        let mode = if local == incoming
            || (self.repo.find_commit(incoming).is_ok()
                && self.repo.graph_descendant_of(local, incoming)?)
        {
            Mode::Current
        } else {
            if self.repo.graph_descendant_of(incoming, local)? {
                Mode::FastForward
            } else {
                let bases = self.repo.merge_bases(local, incoming)?;
                ensure!(!bases.is_empty(), "No common vault history");
                let other =
                    read_snapshot(&self.repo, &self.secret, &self.repo.find_commit(incoming)?)?;
                let mut fields = if bases.len() == 1 {
                    let base =
                        read_snapshot(&self.repo, &self.secret, &self.repo.find_commit(bases[0])?)?;
                    Fields::new(&base.collection, self.collection(), &other.collection)?
                } else {
                    let mut fields =
                        Fields::new(self.collection(), self.collection(), &other.collection)?;
                    fields.whole_vault("Multiple common merge bases; choose one complete state");
                    fields
                };
                fields.check_structure();
                Mode::Diverged(Box::new(fields))
            }
        };
        let mut plan = MergeReview {
            source,
            local,
            incoming,
            mode,
            resumed: false,
            choices: Vec::new(),
        };
        if let Ok(bytes) = fs::read(self.repo.path().join(DEFERRED))
            && let Ok(saved) = sql::unseal::<Checkpoint>(self.repo.path(), &self.secret, &bytes)
            && saved.local == local.to_string()
            && saved.incoming == incoming.to_string()
        {
            plan.resumed = true;
            for (label, choice) in saved.choices {
                if plan.current().is_none_or(|c| c.label != label) {
                    break;
                }
                plan.choose(choice);
            }
        }
        Ok(plan)
    }

    // Transfer only authenticated snapshots and their Git objects, never source refs,
    // config, hooks, or caches. Unpublished objects are harmless if review is cancelled.
    fn import_history(&self, remote: &Repository, incoming: Oid, local: Oid) -> Result<()> {
        let mut walk = self.repo.revwalk()?;
        walk.push(local)?;
        let known = walk.collect::<Result<HashSet<_>, _>>()?;
        let mut stack = vec![incoming];
        let mut new = HashSet::new();
        let mut common = false;
        while let Some(id) = stack.pop() {
            if known.contains(&id) {
                common = true;
                continue;
            }
            if new.insert(id) {
                stack.extend(remote.find_commit(id)?.parent_ids());
            }
        }
        ensure!(
            common,
            "No common vault history. Choose a copy of the same vault, not a separately initialized vault."
        );
        let from = remote.odb()?;
        let to = self.repo.odb()?;
        for id in new {
            let commit = remote.find_commit(id)?;
            let snapshot = super::read_snapshot_in(remote, &self.secret, &commit, self.repo.path())
                .context(
                    "Could not authenticate incoming history with the local vault passphrase",
                )?;
            snapshot.collection.validate()?;
            let tree = commit.tree()?;
            for oid in [
                tree.get_name(BLOB).context("Missing snapshot")?.id(),
                tree.id(),
                id,
            ] {
                let object = from.read(oid)?;
                ensure!(
                    to.write(object.kind(), object.data())? == oid,
                    "Source object hash mismatch"
                );
            }
        }
        Ok(())
    }

    pub(super) fn fast_forward(&mut self, local: Oid, next: Oid) -> Result<()> {
        ensure!(
            self.head == Some(local) && self.repo.graph_descendant_of(next, local)?,
            "Not a fast-forward"
        );
        let snapshot = read_snapshot(&self.repo, &self.secret, &self.repo.find_commit(next)?)?;
        snapshot.collection.validate()?;
        self.repo
            .reference_matching(BRANCH, next, true, local, "Fast-forward vault")?;
        self.head = Some(next);
        self.snapshot = snapshot;
        self.index.take();
        self.session = Default::default();
        Ok(())
    }

    pub fn cancel_merge(&self, review: &MergeReview) -> Result<()> {
        if review.resumed {
            fs::remove_file(self.repo.path().join(DEFERRED))?;
        }
        Ok(())
    }

    pub fn defer_merge(&self, review: &MergeReview) -> Result<()> {
        ensure!(self.head == Some(review.local), "Local vault changed");
        let saved = Checkpoint {
            local: review.local.to_string(),
            incoming: review.incoming.to_string(),
            choices: review.choices.clone(),
        };
        let bytes = sql::seal(self.repo.path(), &self.secret, &saved)?;
        let mut file = tempfile::NamedTempFile::new_in(self.repo.path())?;
        file.write_all(&bytes)?;
        file.persist(self.repo.path().join(DEFERRED))?;
        Ok(())
    }

    pub fn apply_merge(&mut self, review: &MergeReview) -> Result<()> {
        ensure!(
            review.current().is_none(),
            "Resolve all conflicts before applying"
        );
        ensure!(
            Some(review.local) == self.head && self.head == branch_tip(&self.repo)?,
            "Local vault changed; start review again"
        );
        let (remote, reference) = match &review.source {
            Source::Vault(path) => (Repository::open_bare(path)?, BRANCH),
            #[cfg(feature = "sync-client")]
            Source::Tracking => (Repository::open_bare(self.repo.path())?, super::sync::TRACK),
        };
        // Hold the source ref stable across the destination's compare-and-swap. Never update it.
        let mut guard = remote.transaction()?;
        guard.lock_ref(reference).context("Source vault is busy")?;
        ensure!(
            remote.refname_to_id(reference)? == review.incoming,
            "Source vault changed; start review again"
        );
        match &review.mode {
            Mode::Current => return Ok(()),
            Mode::FastForward => {
                self.fast_forward(review.local, review.incoming)?;
            }
            Mode::Diverged(fields) => {
                self.save_with_parent(fields.collection()?, None, Some(review.incoming))?;
            }
        }
        self.session = Default::default();
        let _ = fs::remove_file(self.repo.path().join(DEFERRED));
        Ok(())
    }
}
