use super::{Vault, read_snapshot, sql};
use crate::model::{Collection, Id};
use anyhow::{Context, Result};
use git2::{Commit, Oid, Repository};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::{collections::BTreeMap, fs, io::Write};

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
pub(super) struct Index {
    head: String,
    // Oldest first, allowing constant-growth appends to each snippet's history.
    snippets: BTreeMap<Id, Vec<Entry>>,
    #[serde(skip)]
    pending: usize,
}

impl Index {
    fn load(repo: &Repository, secret: &str) -> Option<Self> {
        let bytes = fs::read(repo.path().join(CACHE)).ok()?;
        sql::unseal(repo.path(), secret, &bytes).ok()
    }

    pub(super) fn append(&mut self, id: Oid, timestamp: i64, activity: &ActivityMap) -> bool {
        self.head = id.to_string();
        self.record(id, timestamp, activity);
        self.pending += 1;
        self.pending.is_multiple_of(CHECKPOINT_INTERVAL)
    }

    fn record(&mut self, id: Oid, timestamp: i64, activity: &ActivityMap) {
        for (&snippet, &activity) in activity {
            self.snippets.entry(snippet).or_default().push(Entry {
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

    fn rebuild(vault: &Vault, head: Oid) -> Result<Self> {
        let checkpoint = Self::load(&vault.repo, &vault.secret);
        let base = checkpoint
            .as_ref()
            .and_then(|index| Oid::from_str(&index.head).ok());
        let mut index = Self {
            head: head.to_string(),
            ..Self::default()
        };
        let mut cursor = Some(head);
        while let Some(id) = cursor {
            if Some(id) == base
                && let Some(checkpoint) = checkpoint
            {
                if id == head {
                    return Ok(checkpoint);
                }
                let index = index.extend_checkpoint(checkpoint);
                index.cache(&vault.repo, &vault.secret);
                return Ok(index);
            }
            let commit = vault.repo.find_commit(id)?;
            index.record(
                id,
                commit.time().seconds(),
                &revision_activity(vault, &commit)?,
            );
            cursor = commit.parent_ids().next();
        }
        for entries in index.snippets.values_mut() {
            entries.reverse();
        }
        index.cache(&vault.repo, &vault.secret);
        Ok(index)
    }

    fn extend_checkpoint(self, mut checkpoint: Self) -> Self {
        for (snippet, entries) in self.snippets {
            checkpoint
                .snippets
                .entry(snippet)
                .or_default()
                .extend(entries.into_iter().rev());
        }
        checkpoint.head = self.head;
        checkpoint
    }

    fn revisions(&self, snippet: Id) -> Result<Vec<Revision>> {
        self.snippets
            .get(&snippet)
            .into_iter()
            .flatten()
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

fn revision_activity(vault: &Vault, commit: &Commit<'_>) -> Result<ActivityMap> {
    if vault.head == Some(commit.id()) {
        return Ok(vault.snapshot.activity.clone());
    }
    Ok(read_snapshot(&vault.repo, &vault.secret, commit)?.activity)
}

impl Vault {
    pub fn history(&self, snippet: Id) -> Result<Vec<Revision>> {
        if self.index.get().is_none() {
            let head = self.head.context("Vault has no committed snapshot")?;
            let index = Index::rebuild(self, head)?;
            let _ = self.index.set(index);
        }
        self.index
            .get()
            .context("Vault history unavailable")?
            .revisions(snippet)
    }
}

pub(super) fn changes(old: &Collection, next: &Collection, restored: Option<Id>) -> ActivityMap {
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
