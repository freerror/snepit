use super::{Activity, Collection, Entry, Index, Snapshot, read_snapshot};
use anyhow::{Result, ensure};
use git2::{Oid, Repository};
use std::collections::{HashMap, HashSet};

/// Evaluate each reachable snapshot once, stopping at an authenticated checkpoint.
/// Release a parent's index on its last use; linear saves only move the index.
pub(super) fn replay(
    repo: &Repository,
    secret: &str,
    head: Oid,
    checkpoint: Option<Index>,
    cancelled: impl Fn() -> bool,
) -> Result<Index> {
    let mut ready = HashMap::new();
    if let Some(index) = checkpoint
        && let Ok(id) = Oid::from_str(&index.dag_head)
    {
        if id == head {
            return Ok(index);
        }
        ready.insert(id, index);
    }
    let mut uses = HashMap::<Oid, usize>::new();
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    let mut stack = vec![(head, false)];
    while let Some((id, expanded)) = stack.pop() {
        ensure!(!cancelled(), "History load cancelled");
        if expanded {
            order.push(id);
        } else if !ready.contains_key(&id) && seen.insert(id) {
            stack.push((id, true));
            for parent in repo.find_commit(id)?.parent_ids() {
                *uses.entry(parent).or_default() += 1;
                stack.push((parent, false));
            }
        }
    }
    for id in order {
        ensure!(!cancelled(), "History load cancelled");
        let commit = repo.find_commit(id)?;
        let mut snapshot = read_snapshot(repo, secret, &commit)?;
        let mut parents = commit.parent_ids().map(|p| {
            let count = uses.get_mut(&p).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.remove(&p).unwrap()
            } else {
                ready[&p].clone()
            }
        });
        let mut index = parents.next().unwrap_or_default();
        if let Some(incoming) = parents.next() {
            let first = read_snapshot(repo, secret, &commit.parent(0)?)?.collection;
            let second = read_snapshot(repo, secret, &commit.parent(1)?)?.collection;
            index.join(incoming, &mut snapshot, &first, &second);
        }
        index.record(id, commit.time().seconds(), &snapshot);
        ready.insert(id, index);
    }
    let index = ready.remove(&head).unwrap();
    index.cache(repo, secret);
    Ok(index)
}

impl Index {
    fn join(
        &mut self,
        other: Self,
        merged: &mut Snapshot,
        first: &Collection,
        second: &Collection,
    ) {
        let project = |c: &Collection, id: &_| {
            c.projects.contains_key(id) || c.deleted_projects.contains_key(id)
        };
        if merged.whole_incoming == Some(true) {
            self.snippets.retain(|id, _| {
                if other.snippets.contains_key(id) || !project(second, id) {
                    return true;
                }
                merged.activity.remove(id);
                false
            });
        }
        for (id, mut incoming) in other.snippets {
            let unopposed = !self.snippets.contains_key(&id) && !project(first, &id);
            let changed = merged.activity.get(&id);
            match self.snippets.get_mut(&id) {
                Some(local)
                    if local
                        .entries
                        .iter()
                        .any(|e| e.hash == incoming.entries[0].hash)
                        || (other.sync_anchor && incoming.entries[0].hash == other.dag_head) =>
                {
                    // Shared capture, or an agreed sync anchor introducing this item.
                    append_unique(&mut local.entries, incoming.entries);
                }
                Some(local)
                    if incoming
                        .entries
                        .iter()
                        .any(|e| e.hash == local.entries[0].hash) =>
                {
                    // The first local row was an anchor: insert the real capture and
                    // its edits before it, retaining any later local edits.
                    append_unique(&mut incoming.entries, std::mem::take(&mut local.entries));
                    local.entries = incoming.entries;
                }
                // Independent allocations share a number, not a history. Merge activity
                // is relative to parent zero: an unchanged item kept that parent's copy.
                _ if (unopposed && incoming.deleted_at.is_some())
                    || merged
                        .whole_incoming
                        .unwrap_or(unopposed || changed.is_some()) =>
                {
                    if matches!(changed, Some(Activity::Deleted)) {
                        // The deletion is relative to the rejected local snippet; keep
                        // the selected incoming lineage's own recovery point instead.
                        merged.activity.remove(&id);
                    }
                    self.snippets.insert(id, incoming);
                }
                _ => (),
            }
        }
    }
}

fn append_unique(entries: &mut Vec<Entry>, mut other: Vec<Entry>) {
    let known: HashSet<_> = entries.iter().map(|e| &e.hash).collect();
    other.retain(|e| !known.contains(&e.hash));
    entries.append(&mut other);
}
