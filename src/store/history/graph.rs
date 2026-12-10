use super::{CACHE, Catalog, Index, delta, read_snapshot, sql};
use anyhow::{Result, ensure};
use git2::{Oid, Repository, Sort};
use std::collections::{HashMap, HashSet};

/// Git orders the commits; a fork copies only recovery state, never revision rows.
pub(super) fn replay(
    repo: &Repository,
    secret: &str,
    head: Oid,
    cancelled: impl Fn() -> bool,
) -> Result<Index> {
    let previous: Index = std::fs::read(repo.path().join(CACHE))
        .ok()
        .and_then(|bytes| sql::unseal(repo.path(), secret, &bytes).ok())
        .unwrap_or_default();
    ensure!(!cancelled(), "History load cancelled");
    if previous.tip == head.to_string() {
        return Ok(previous);
    }
    let mut cache = previous.journal;
    let mut walk = repo.revwalk()?;
    walk.set_sorting(Sort::TOPOLOGICAL)?;
    walk.push(head)?;
    let mut seen_parents = HashSet::new();
    let mut order = Vec::new();
    for id in walk {
        ensure!(!cancelled(), "History load cancelled");
        #[cfg(all(test, any(target_os = "linux", windows)))]
        super::super::tests::HISTORY_VISITS.set(super::super::tests::HISTORY_VISITS.get() + 1);
        let commit = repo.find_commit(id?)?;
        // Replay runs in reverse: the first child seen owns the parent's last use.
        let parents: Vec<_> = commit
            .parent_ids()
            .map(|p| (p, seen_parents.insert(p)))
            .collect();
        order.push((commit, parents));
    }
    let mut index = Index::default();
    let mut ready = HashMap::<Oid, Catalog>::new();
    for (commit, parents) in order.into_iter().rev() {
        ensure!(!cancelled(), "History load cancelled");
        let id = commit.id();
        let events = match cache.remove(&id.to_string()) {
            Some(events) => events,
            None => delta(&read_snapshot(repo, secret, &commit)?),
        };
        let mut parents = parents.into_iter().map(|(p, last)| {
            if last {
                ready.remove(&p).unwrap()
            } else {
                ready[&p].clone()
            }
        });
        index.catalog = parents.next().unwrap_or_default();
        if let Some(incoming) = parents.next() {
            for (uuid, state) in incoming {
                index.catalog.entry(uuid).or_insert(state);
            }
        }
        index.record(id, commit.time().seconds(), events);
        ready.insert(id, std::mem::take(&mut index.catalog));
    }
    index.catalog = ready.remove(&head).unwrap();
    index.cache(repo, secret);
    Ok(index)
}
