use super::{BLOB, Vault, history::Activity, sql, write_commit};
use crate::model::{Draft, Snippet};
use anyhow::{Context, Result, bail};
use git2::{Oid, Repository, Signature};
use std::{fs, os::unix::fs::PermissionsExt};
use zeroize::Zeroizing;

fn key() -> Zeroizing<String> {
    Zeroizing::new("test-only vault phrase".into())
}

#[test]
fn failed_initialization_is_retryable_and_never_replaces_a_destination() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let error = Vault::init_with(&path, key(), || bail!("Injected before first commit"))
        .err()
        .context("Expected initialization to fail")?;
    assert_eq!(error.to_string(), "Injected before first commit");
    assert_eq!(fs::read_dir(temp.path())?.count(), 0);
    drop(Vault::init(&path, key())?);
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o700);
    assert!(Vault::open(&path, key()).is_ok());

    let collision = temp.path().join("collision");
    let error = Vault::init_with(&collision, key(), || {
        fs::create_dir(&collision)?;
        Ok(())
    })
    .err()
    .context("Expected publication to fail")?;
    assert!(error.to_string().contains("destination must not exist"));
    assert_eq!(fs::read_dir(&collision)?.count(), 0);
    assert_eq!(fs::read_dir(temp.path())?.count(), 2);

    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    assert!(Vault::open(&path, key()).is_err());
    Ok(())
}

#[test]
fn workspace_saves_do_not_copy_history_into_git() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut vault = Vault::init(&path, key())?;
    let baseline = blob_size(&vault.repo, vault.head.unwrap())?;
    vault.update(|data| {
        for _ in 0..500 {
            data.add_snippet(Snippet {
                title: "Temporary".into(),
                ..Snippet::default()
            });
        }
        Ok(())
    })?;
    vault.update(|data| {
        data.snippets.clear();
        Ok(())
    })?;
    let mut total = 0;
    // Cross a checkpoint boundary while alternating scratch and draft changes.
    for i in 0..40 {
        vault.update(|data| {
            if i % 2 == 0 {
                data.scratch = format!("scratch {i}");
            } else {
                data.draft = Some(Draft::Snippet(
                    None,
                    Snippet {
                        body: format!("draft {i}"),
                        ..Snippet::default()
                    },
                ));
            }
            Ok(())
        })?;
        total += blob_size(&vault.repo, vault.head.unwrap())?;
    }
    assert_eq!(
        total,
        40 * baseline,
        "workspace snapshots grew with historical activity"
    );
    drop(vault);
    let vault = Vault::open(&path, key())?;
    let history = vault.history(1)?;
    assert_eq!(
        history.iter().map(|r| r.action).collect::<Vec<_>>(),
        ["Deleted", "Captured"]
    );
    Ok(())
}

fn blob_size(repo: &Repository, commit: Oid) -> Result<usize> {
    let tree = repo.find_commit(commit)?.tree()?;
    let entry = tree.get_name(BLOB).context("missing snapshot")?;
    Ok(repo.find_blob(entry.id())?.size())
}

#[test]
fn legacy_history_rebuilds_and_corrupt_checkpoint_is_disposable() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let vault = Vault::init(&path, key())?;
    let id = append_legacy_snapshot(&vault)?;
    drop(vault);
    let mut vault = Vault::open(&path, key())?;
    assert_eq!(vault.history(id)?[0].action, "Captured");
    vault.update(|data| {
        data.snippets.get_mut(&id).unwrap().body = "new".into();
        Ok(())
    })?;
    drop(vault);

    let cache = path.join("snepit-history.db");
    assert!(!fs::read(&cache)?.starts_with(b"SQLite format 3\0"));
    // Use the stale checkpoint and replay newer commits.
    let vault = Vault::open(&path, key())?;
    let history = vault.history(id)?;
    assert_eq!(
        history.iter().map(|r| r.action).collect::<Vec<_>>(),
        ["Updated", "Captured"]
    );
    drop(vault);

    fs::write(cache, b"corrupt cache")?;
    let vault = Vault::open(&path, key())?;
    let rebuilt = vault.history(id)?;
    assert_eq!(
        rebuilt.iter().map(|r| r.hash()).collect::<Vec<_>>(),
        history.iter().map(|r| r.hash()).collect::<Vec<_>>()
    );
    assert_eq!(vault.version(&rebuilt[1])?.body, "legacy");
    Ok(())
}

fn append_legacy_snapshot(vault: &Vault) -> Result<u64> {
    let mut collection = vault.collection().clone();
    let id = collection.add_snippet(Snippet {
        title: "Legacy".into(),
        body: "legacy".into(),
        ..Snippet::default()
    });
    let legacy = serde_json::json!({
        "parent": vault.head.map(|id| id.to_string()),
        "collection": collection,
        "activity": [{}, { id.to_string(): Activity::Captured }],
    });
    let bytes = sql::seal(vault.repo.path(), &vault.secret, &legacy)?;
    let signer = Signature::now("test", "test@localhost")?;
    let commit = write_commit(&vault.repo, vault.head, &bytes, &signer)?;
    vault
        .repo
        .reference(super::BRANCH, commit, true, "Legacy save")?;
    Ok(id)
}
