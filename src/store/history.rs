mod graph;
mod recovery;
pub use recovery::SnippetRecovery;

use super::{Snapshot, Vault, read_snapshot, sql};
use crate::model::{Collection, Id};
use anyhow::{Context, Result};
use git2::{Oid, Repository};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    io::Write,
    path::PathBuf,
};
use zeroize::Zeroizing;

const CACHE: &str = "snepit-history.db";
const CHECKPOINT_INTERVAL: usize = 32;

pub(super) type ActivityMap = BTreeMap<Id, Activity>;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) enum Activity {
    Added,
    Updated,
    Archived,
    Unarchived,
    Deleted,
    Restored,
    Synced,
    Captured,
}

impl Activity {
    fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Captured => "Captured",
            Self::Updated => "Updated",
            Self::Archived => "Archived",
            Self::Unarchived => "Unarchived",
            Self::Deleted => "Deleted",
            Self::Synced => "Synced",
            Self::Restored => "Restored version",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Revision {
    pub(super) commit: Oid,
    pub(super) snippet: Id,
    pub timestamp: i64,
    pub action: &'static str,
    prefix: usize,
}

impl Revision {
    pub fn hash(&self) -> String {
        self.commit.to_string()
    }

    pub fn short_id(&self) -> String {
        self.hash()[..self.prefix].into()
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    title: String,
    deleted_at: Option<String>,
}

type Catalog = BTreeMap<Id, State>;

// Cache authenticated changes, not branch-specific interpretations. A new merge
// can reuse these deltas even when its fork predates the checkpoint.
type Delta = BTreeMap<Id, (Activity, Option<String>)>;
type Journal = BTreeMap<String, Delta>;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Index {
    tip: String,
    journal: Journal,
    snippets: BTreeMap<Id, Vec<(String, i64, Activity)>>,
    catalog: Catalog,
}

impl Index {
    pub(super) fn append(&mut self, id: Oid, timestamp: i64, snapshot: &Snapshot) -> bool {
        self.record(id, timestamp, delta(snapshot));
        self.journal.len().is_multiple_of(CHECKPOINT_INTERVAL)
    }

    fn record(&mut self, id: Oid, timestamp: i64, delta: Delta) {
        self.tip = id.to_string();
        for (&snippet, (activity, title)) in &delta {
            let rows = self.snippets.entry(snippet).or_default();
            let history = self.catalog.entry(snippet).or_default();
            // A first-parent addition can reinstate a deleted UUID (merge,
            // undo or explicit recovery). Only the index knows its prior life.
            let activity = match *activity {
                Activity::Added | Activity::Captured | Activity::Synced
                    if history.deleted_at.is_some() =>
                {
                    Activity::Restored
                }
                other => other,
            };
            history.deleted_at = matches!(activity, Activity::Deleted).then(|| id.to_string());
            if let Some(title) = title {
                history.title.clone_from(title);
            }
            rows.push((self.tip.clone(), timestamp, activity));
        }
        self.journal.insert(id.to_string(), delta);
    }

    pub(super) fn cache(&self, repo: &Repository, secret: &str) {
        // Git is authoritative. A cache write failure or a cache for a racing
        // writer's tip can never make a committed save fail or hide new history.
        let _ = self.write_cache(repo, secret);
    }

    fn write_cache(&self, repo: &Repository, secret: &str) -> Result<()> {
        let bytes = sql::seal(repo.path(), secret, self)?;
        let mut file = tempfile::NamedTempFile::new_in(repo.path())?;
        file.write_all(&bytes)?;
        file.persist(repo.path().join(CACHE))?;
        Ok(())
    }

    fn revisions(&self, snippet: Id) -> Result<Vec<Revision>> {
        let mut rows = Vec::new();
        for (hash, timestamp, activity) in self.snippets.get(&snippet).into_iter().flatten().rev() {
            rows.push(Revision {
                commit: Oid::from_str(hash)?,
                snippet,
                timestamp: *timestamp,
                action: activity.label(),
                prefix: 8,
            });
        }
        // A partial-sync copy can be reachable before its independent original capture.
        if let Some(i) = rows
            .iter()
            .position(|r| r.action == Activity::Captured.label())
        {
            rows[i..].rotate_left(1);
        }
        let width = (4..20)
            .find(|&n| {
                let mut seen = HashSet::new();
                rows.iter().all(|r| seen.insert(&r.commit.as_bytes()[..n]))
            })
            .unwrap_or(20);
        for row in &mut rows {
            row.prefix = 2 * width;
        }
        Ok(rows)
    }
}

#[cfg(test)]
#[test]
fn revision_labels_extend_colliding_commit_prefixes() -> Result<()> {
    let snippet = Id::new_v4();
    let mut index = Index::default();
    index.snippets.insert(
        snippet,
        ["deadbeef0", "deadbeef1"]
            .map(|prefix| (format!("{prefix:0<40}"), 0, Activity::Updated))
            .into(),
    );
    let rows = index.revisions(snippet)?;
    assert_eq!(
        rows.iter().map(Revision::short_id).collect::<Vec<_>>(),
        ["deadbeef10", "deadbeef00"]
    );
    Ok(())
}

fn delta(snapshot: &Snapshot) -> Delta {
    snapshot
        .activity
        .iter()
        .map(|(&id, &a)| {
            let title = snapshot
                .collection
                .snippets
                .get(&id)
                .map(|s| s.title.clone());
            let action = match (a, snapshot.captured_additions) {
                (Activity::Added, Some(true)) => Activity::Captured,
                (Activity::Added, Some(false)) => Activity::Synced,
                _ => a,
            };
            (id, (action, title))
        })
        .collect()
}

/// An owned request for a specific immutable Git tip. Run it off the UI thread.
pub struct HistoryJob {
    path: PathBuf,
    secret: Zeroizing<String>,
    head: Oid,
}

pub struct PreparedHistory {
    head: Oid,
    index: Index,
}

impl HistoryJob {
    pub fn run(self, cancelled: impl Fn() -> bool) -> Result<PreparedHistory> {
        let repo = Repository::open_bare(&self.path)?;
        let index = graph::replay(&repo, &self.secret, self.head, cancelled)?;
        Ok(PreparedHistory {
            head: self.head,
            index,
        })
    }
}

impl Vault {
    pub fn history_job(&self) -> Option<HistoryJob> {
        if self.index.get().is_some() {
            return None;
        }
        Some(HistoryJob {
            path: self.repo.path().to_path_buf(),
            secret: self.secret.clone(),
            head: self.head?,
        })
    }

    pub fn accept_history(&self, history: PreparedHistory) {
        if self.head == Some(history.head) {
            let _ = self.index.set(history.index);
        }
    }

    /// Return `None` if the index has not been prepared; never scan Git here.
    pub fn cached_history(&self, snippet: Id) -> Result<Option<Vec<Revision>>> {
        self.index
            .get()
            .map(|index| index.revisions(snippet))
            .transpose()
    }

    pub fn history(&self, snippet: Id) -> Result<Vec<Revision>> {
        self.history_index()?.revisions(snippet)
    }

    fn history_index(&self) -> Result<&Index> {
        if self.index.get().is_none() {
            let head = self.head.context("Vault has no committed snapshot")?;
            let index = graph::replay(&self.repo, &self.secret, head, || false)?;
            let _ = self.index.set(index);
        }
        self.index.get().context("Vault history unavailable")
    }
}

pub(super) fn changes(old: &Collection, next: &Collection, restored: Option<Id>) -> ActivityMap {
    let mut activity = BTreeMap::new();
    for (id, item) in &next.snippets {
        let event = match old.snippets.get(id) {
            _ if restored == Some(*id) => Activity::Restored,
            None => Activity::Added,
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
