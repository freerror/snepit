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
    if base.needs_allocation_choice(&ours, &theirs) {
        return Ok(pending);
    }
    let (combined, conflict) = compatible(&base, &theirs, &ours)?;
    if !conflict {
        return Ok(same(revision(
            repo,
            secret,
            (local, &ours),
            Some(remote),
            combined,
        )?));
    }
    // An anchor with a higher next_id would make disputed new IDs look shared on
    // the next sync, even if a later template now refers to different snippets.
    if ours.snippets.iter().any(|(id, item)| {
        !base.previously_allocated(*id)
            && theirs.snippets.get(id).is_some_and(|other| other != item)
    }) {
        return Ok(pending);
    }
    // Never acknowledge the conflicting parent as merged. Each side can still advance
    // independent changes while retaining its own version of unresolved fields.
    let (partial, _) = compatible(&base, &ours, &theirs)?;
    if partial == ours && combined == theirs {
        return Ok(pending);
    }
    // Some combinations of independently valid choices have no valid common
    // intermediate state (e.g. a project deletion with a dependent snippet).
    // In that case mirror the immutable tip but leave both live states for review.
    let Ok(common) = agreed(&base, &theirs, &ours) else {
        return Ok(pending);
    };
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
        collection,
        parent: parent_hash(Some(first)),
        merged_parent: parent_hash(merged),
        whole_incoming: None,
        // Only the agreed anchor is synthesized directly on the merge base.
        sync_anchor: merged.is_none(),
    };
    let bytes = sql::seal(repo.path(), secret, &snapshot)?;
    write_commit(
        repo,
        std::iter::once(first).chain(merged),
        &bytes,
        &Signature::now("snepit", "vault@localhost")?,
    )
}
