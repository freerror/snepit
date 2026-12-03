mod recovery;
pub use recovery::SnippetRecovery;

use super::{Snapshot, Vault, read_snapshot, sql};
use crate::model::{Collection, Id};
use anyhow::{Context, Result, ensure};
use git2::{Oid, Repository};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};
use zeroize::Zeroizing;

const CACHE: &str = "snepit-history.db";
const CHECKPOINT_INTERVAL: usize = 32;

pub(super) type ActivityMap = BTreeMap<Id, Activity>;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) enum Activity {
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

pub(super) fn read_activity<'de, D: Deserializer<'de>>(d: D) -> Result<ActivityMap, D::Error> {
    type JsonMap = BTreeMap<String, Activity>;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Current(JsonMap),
        Legacy(Vec<JsonMap>),
    }
    let activity = match Stored::deserialize(d)? {
        Stored::Current(activity) => activity,
        // Older vaults embedded the whole index, oldest revision first.
        Stored::Legacy(mut history) => history
            .pop()
            .ok_or_else(|| de::Error::custom("Missing revision activity"))?,
    };
    activity
        .into_iter()
        .map(|(id, event)| Ok((id.parse().map_err(de::Error::custom)?, event)))
        .collect()
}

#[derive(Debug, Clone)]
pub struct Revision {
    pub(super) commit: Oid,
    pub(super) snippet: Id,
    pub timestamp: i64,
    pub action: &'static str,
}

impl Revision {
    pub fn hash(&self) -> String {
        self.commit.to_string()
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    hash: String,
    timestamp: i64,
    activity: Activity,
}

#[derive(Default, Serialize, Deserialize)]
struct SnippetHistory {
    title: String,
    entries: Vec<Entry>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Index {
    head: String,
    // Oldest first, allowing constant-growth appends to each snippet's history.
    snippets: BTreeMap<Id, SnippetHistory>,
    #[serde(skip)]
    pending: usize,
}

impl Index {
    fn load(repo: &Repository, secret: &str) -> Option<Self> {
        let bytes = fs::read(repo.path().join(CACHE)).ok()?;
        sql::unseal(repo.path(), secret, &bytes).ok()
    }

    pub(super) fn append(&mut self, id: Oid, timestamp: i64, snapshot: &Snapshot) -> bool {
        self.record(id, timestamp, snapshot);
        self.pending += 1;
        self.pending.is_multiple_of(CHECKPOINT_INTERVAL)
    }

    fn record(&mut self, id: Oid, timestamp: i64, snapshot: &Snapshot) {
        self.head = id.to_string();
        for (&snippet, &activity) in &snapshot.activity {
            let history = self.snippets.entry(snippet).or_default();
            if let Some(item) = snapshot.collection.snippets.get(&snippet) {
                history.title.clone_from(&item.title);
            }
            history.entries.push(Entry {
                hash: id.to_string(),
                timestamp,
                activity,
            });
        }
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

    fn rebuild(
        repo: &Repository,
        secret: &str,
        head: Oid,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self> {
        let checkpoint = Self::load(repo, secret);
        let base = checkpoint
            .as_ref()
            .and_then(|index| Oid::from_str(&index.head).ok());
        let mut pending = Vec::new();
        let mut cursor = Some(head);
        let mut index = loop {
            ensure!(!cancelled(), "History load cancelled");
            let Some(id) = cursor else {
                break Self::default();
            };
            if Some(id) == base
                && let Some(checkpoint) = checkpoint
            {
                break checkpoint;
            }
            pending.push(id);
            cursor = repo.find_commit(id)?.parent_ids().next();
        };
        if !pending.is_empty() {
            // Replay oldest first: a deletion retains the last live title.
            for id in pending.into_iter().rev() {
                ensure!(!cancelled(), "History load cancelled");
                let commit = repo.find_commit(id)?;
                let snapshot = read_snapshot(repo, secret, &commit)?;
                index.record(id, commit.time().seconds(), &snapshot);
            }
            index.cache(repo, secret);
        }
        Ok(index)
    }

    fn revisions(&self, snippet: Id) -> Result<Vec<Revision>> {
        self.snippets
            .get(&snippet)
            .into_iter()
            .flat_map(|history| &history.entries)
            .rev()
            .map(|entry| {
                Ok(Revision {
                    commit: Oid::from_str(&entry.hash)?,
                    snippet,
                    timestamp: entry.timestamp,
                    action: entry.activity.label(),
                })
            })
            .collect()
    }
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
        let index = Index::rebuild(&repo, &self.secret, self.head, cancelled)?;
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
            let index = Index::rebuild(&self.repo, &self.secret, head, || false)?;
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
            None if old.previously_allocated(*id) => Activity::Restored,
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
