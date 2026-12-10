use super::{Entry, Index, read_snapshot};
use anyhow::{Result, ensure};
use git2::{Oid, Repository};
use std::collections::{HashMap, HashSet, btree_map::Entry as Slot};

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
        let snapshot = read_snapshot(repo, secret, &commit)?;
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
            index.join(incoming);
        }
        index.record(id, commit.time().seconds(), &snapshot);
        ready.insert(id, index);
    }
    let index = ready.remove(&head).unwrap();
    index.cache(repo, secret);
    Ok(index)
}

impl Index {
    fn join(&mut self, other: Self) {
        for (id, mut incoming) in other.snippets {
            match self.snippets.entry(id) {
                Slot::Vacant(slot) => {
                    slot.insert(incoming);
                }
                Slot::Occupied(mut slot) => {
                    let local = slot.get_mut();
                    // A partial sync may introduce a synthetic capture before we
                    // receive the original. Put the actual capture and edits first.
                    if incoming.entries[0].hash != local.entries[0].hash
                        && incoming
                            .entries
                            .iter()
                            .any(|e| e.hash == local.entries[0].hash)
                    {
                        std::mem::swap(&mut local.entries, &mut incoming.entries);
                    }
                    append_unique(&mut local.entries, incoming.entries);
                }
            }
        }
    }
}

fn append_unique(entries: &mut Vec<Entry>, mut other: Vec<Entry>) {
    let known: HashSet<_> = entries.iter().map(|e| &e.hash).collect();
    other.retain(|e| !known.contains(&e.hash));
    entries.append(&mut other);
}
