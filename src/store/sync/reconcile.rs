use super::super::{
    Snapshot, changes,
    merge::{agreed, compatible},
    parent_hash, read_snapshot, sql, write_commit,
};
use crate::model::Collection;
use anyhow::{Result, ensure};
use git2::{Oid, Repository, Signature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub local: Oid,
    pub mirror: Oid,
    pub conflict: bool,
}

pub(super) fn reconcile(
    repo: &Repository,
    secret: &str,
    local: Oid,
    remote: Option<Oid>,
) -> Result<Plan> {
    let Some(remote) = remote else {
        return Ok(same(local));
    };
    if local == remote || repo.graph_descendant_of(local, remote)? {
        return Ok(same(local));
    }
    if repo.graph_descendant_of(remote, local)? {
        return Ok(same(remote));
    }
    diverged(repo, secret, local, remote)
}

fn same(tip: Oid) -> Plan {
    Plan {
        local: tip,
        mirror: tip,
        conflict: false,
    }
}

fn diverged(repo: &Repository, secret: &str, local: Oid, remote: Oid) -> Result<Plan> {
    let bases = repo.merge_bases(local, remote)?;
    ensure!(!bases.is_empty(), "No common vault history");
    let pending = Plan {
        local,
        mirror: remote,
        conflict: true,
    };
    if bases.len() > 1 {
        return Ok(pending);
    }
    let load =
        |id| -> Result<_> { Ok(read_snapshot(repo, secret, &repo.find_commit(id)?)?.collection) };
    let (base, ours, theirs) = (load(bases[0])?, load(local)?, load(remote)?);
    let (mut combined, conflict) = compatible(&base, &theirs, &ours)?;
    if !conflict {
        return Ok(same(revision(
            repo,
            secret,
            (local, &ours),
            Some(remote),
            combined,
        )?));
    }
    // Never acknowledge the conflicting parent as merged. Each side can still advance
    // independent changes while retaining its own version of unresolved fields.
    let (mut partial, _) = compatible(&base, &ours, &theirs)?;
    if partial == ours && combined == theirs {
        return Ok(pending);
    }
    // Some combinations of independently valid choices have no valid common
    // intermediate state (e.g. a project deletion with a dependent snippet).
    // In that case mirror the immutable tip but leave both live states for review.
    let Ok(mut common) = agreed(&base, &theirs, &ours) else {
        return Ok(pending);
    };
    // A recovery pointer isn't a Git edge. Hold back only deletions whose
    // pre-deletion snapshot would be unreachable from this partial tip.
    for (tip, parent, next) in [
        (bases[0], &base, &mut common),
        (local, &ours, &mut partial),
        (remote, &theirs, &mut combined),
    ] {
        let mut deferred = Vec::new();
        for (&id, entry) in &next.deleted_projects {
            if parent.deleted_projects.get(&id) == Some(entry) {
                continue;
            }
            let source = Oid::from_str(&entry.revision)?;
            if source != tip && !repo.graph_descendant_of(tip, source)? {
                deferred.push((id, source));
            }
        }
        for (id, source) in deferred {
            next.deleted_projects.remove(&id);
            if let Some(old) = parent.deleted_projects.get(&id) {
                next.deleted_projects.insert(id, old.clone());
            }
            let (projects, snippets) = load(source)?.subtree(id)?;
            for key in projects {
                if let Some(item) = parent.projects.get(&key) {
                    next.projects.entry(key).or_insert_with(|| item.clone());
                }
            }
            for key in snippets {
                if let Some(item) = parent.snippets.get(&key) {
                    next.snippets.entry(key).or_insert_with(|| item.clone());
                }
            }
        }
        if next.validate().is_err() {
            return Ok(pending);
        }
    }
    if common == base {
        return Ok(pending);
    }
    let anchor = revision(repo, secret, (bases[0], &base), None, common)?;
    Ok(Plan {
        mirror: revision(repo, secret, (remote, &theirs), Some(anchor), combined)?,
        local: revision(repo, secret, (local, &ours), Some(anchor), partial)?,
        conflict: true,
    })
}
fn revision(
    repo: &Repository,
    secret: &str,
    parent: (Oid, &Collection),
    merged: Option<Oid>,
    collection: Collection,
) -> Result<Oid> {
    let (first, previous) = parent;
    if merged.is_none() && previous == &collection {
        return Ok(first);
    }
    let snapshot = Snapshot {
        activity: changes(previous, &collection, None),
        captured_additions: Some(false),
        collection,
        parent: parent_hash(Some(first)),
        merged_parent: parent_hash(merged),
    };
    let bytes = sql::seal(repo.path(), secret, &snapshot)?;
    write_commit(
        repo,
        std::iter::once(first).chain(merged),
        &bytes,
        &Signature::now("snepit", "vault@localhost")?,
    )
}
