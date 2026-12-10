use crate::Vault;
use crate::model::{Draft, Project, Snippet, Status, parse_tags};
use crate::query::{Filter, Sort};
use anyhow::Result;
use git2::{ObjectType, Repository, Signature};
use std::path::Path;
use zeroize::Zeroizing;

thread_local! { pub(super) static SNAPSHOT_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

thread_local! { pub(super) static HISTORY_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// Three indistinguishable offline captures in an independently created project.
pub(super) fn offline_captures(
    vault: &mut Vault,
) -> Result<(crate::model::Id, [crate::model::Id; 3])> {
    vault.update(|c| {
        let project = c.add_project(Project {
            title: "Offline".into(),
            ..Default::default()
        });
        let ids = std::array::from_fn(|_| {
            c.add_snippet(Snippet {
                title: "Same title".into(),
                body: "Same text".into(),
                project: Some(project),
                ..Default::default()
            })
        });
        Ok((project, ids))
    })
}

const KEY: &str = "correct battery for the vault";

fn key(text: &str) -> Zeroizing<String> {
    Zeroizing::new(text.into())
}

fn assert_opaque(path: &Path) -> Result<()> {
    let repo = Repository::open_bare(path)?;
    let odb = repo.odb()?;
    let mut ids = Vec::new();
    odb.foreach(|id| {
        ids.push(*id);
        true
    })?;
    let secrets = [
        "private-project",
        "private-title",
        "private-first",
        "private-second",
        "private-tag",
        "private-note",
        "private-draft",
        "private-scratch",
        KEY,
    ];
    for id in ids {
        let object = odb.read(id)?;
        for secret in secrets {
            assert!(
                !object
                    .data()
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes())
            );
        }
        if object.kind() == ObjectType::Blob {
            assert!(!object.data().starts_with(b"SQLite format 3\0"));
            let file = tempfile::NamedTempFile::new()?;
            std::fs::write(file.path(), object.data())?;
            let db = rusqlite::Connection::open(file.path())?;
            assert!(
                db.query_row("SELECT payload FROM snapshot", [], |_| Ok(()))
                    .is_err()
            );
        }
    }
    assert!(!std::fs::read_dir(path)?.any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".tmp")
    }));
    Ok(())
}

#[test]
fn encrypted_history_is_durable_and_restore_appends() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault");
    let mut vault = Vault::init(&path, key(KEY))?;
    let id = vault.update(|data| {
        let project = data.add_project(Project {
            title: "private-project".into(),
            ..Project::default()
        });
        let id = data.add_snippet(Snippet {
            title: "private-title".into(),
            body: "private-first".into(),
            notes: "private-note".into(),
            tags: parse_tags("private-tag"),
            project: Some(project),
            ..Snippet::default()
        });
        Ok(id)
    })?;
    vault.update(|data| {
        data.snippets.get_mut(&id).unwrap().body = "private-second".into();
        data.scratch = "private-scratch".into();
        data.draft = Some(Draft::Snippet(
            None,
            Snippet {
                body: "private-draft".into(),
                ..Snippet::default()
            },
        ));
        Ok(())
    })?;
    drop(vault);
    assert!(Vault::open(&path, key("wrong password")).is_err());
    let mut vault = Vault::open(&path, key(KEY))?;
    assert_eq!(vault.collection().scratch, "private-scratch");
    assert!(
        matches!(&vault.collection().draft, Some(Draft::Snippet(None, s)) if s.body == "private-draft")
    );
    let revisions = vault.history(id)?;
    assert_eq!(revisions.len(), 2);
    assert_eq!(vault.version(&revisions[1])?.body, "private-first");
    vault.restore_body(&revisions[1])?;
    drop(vault);
    let vault = Vault::open(&path, key(KEY))?;
    assert_eq!(vault.collection().snippets[&id].body, "private-first");
    let after = vault.history(id)?;
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].action, "Restored version");
    assert_eq!(after[1].hash(), revisions[0].hash());
    assert_eq!(vault.version(&after[1])?.body, "private-second");
    assert_opaque(&path)
}

#[test]
fn stale_writers_and_invalid_hierarchies_do_not_publish() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault");
    let mut writer = Vault::init(&path, key(KEY))?;
    let (parent, child) = writer.update(|data| {
        let parent = data.add_project(Project {
            title: "Parent".into(),
            ..Project::default()
        });
        let child = data.add_project(Project {
            title: "Child".into(),
            parent: Some(parent),
            ..Project::default()
        });
        Ok((parent, child))
    })?;
    assert!(
        writer
            .update(|data| {
                data.projects.get_mut(&parent).unwrap().parent = Some(child);
                Ok(())
            })
            .is_err()
    );
    advance_without_session_lock(&writer)?;
    let error = writer
        .update(|data| {
            data.scratch = "stale overwrite".into();
            Ok(())
        })
        .unwrap_err();
    assert!(error.to_string().contains("changed on disk"));
    assert!(writer.collection().scratch.is_empty());
    assert!(writer.undo().is_err());
    assert!(writer.can_undo() && !writer.can_redo());
    assert_eq!(writer.collection().project_path(child), "Parent / Child");
    drop(writer);
    let observed = Vault::open(&path, key(KEY))?;
    assert!(observed.collection().scratch.is_empty());
    assert_eq!(observed.collection().project_path(child), "Parent / Child");
    Ok(())
}

fn advance_without_session_lock(vault: &Vault) -> Result<()> {
    let snapshot: super::Snapshot = super::Snapshot {
        collection: vault.collection().clone(),
        parent: super::parent_hash(vault.head),
        merged_parent: None,
        activity: Default::default(),
        captured_additions: None,
    };
    let bytes = super::sql::seal(vault.repo.path(), &vault.secret, &snapshot)?;
    let signer = Signature::now("test", "test@localhost")?;
    let id = super::write_commit(&vault.repo, vault.head, &bytes, &signer)?;
    vault
        .repo
        .reference(super::BRANCH, id, true, "External Git write")?;
    Ok(())
}

#[test]
fn moving_a_valid_snapshot_to_a_different_parent_is_rejected() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault");
    let mut vault = Vault::init(&path, key(KEY))?;
    for scratch in ["first", "second"] {
        vault.update(|data| {
            data.scratch = scratch.into();
            Ok(())
        })?;
    }
    drop(vault);

    let repo = Repository::open_bare(&path)?;
    let tip = repo.head()?.peel_to_commit()?;
    let tree = tip.tree()?;
    let signer = Signature::now("test", "test@localhost")?;
    repo.commit(
        Some(super::BRANCH),
        &signer,
        &signer,
        "Alter Git parent without changing the encrypted database",
        &tree,
        // Writing refs via commit requires an immediate parent matching HEAD;
        // adding HEAD as the wrong parent meets that condition.
        &[&tip],
    )?;
    let error = Vault::open(&path, key(KEY)).err().unwrap();
    assert!(error.to_string().contains("does not match its Git parent"));
    Ok(())
}

#[test]
fn search_composes_with_context_subtree_status_and_archive() {
    let mut data = crate::model::Collection::default();
    let root = data.add_project(Project {
        title: "Development".into(),
        ..Project::default()
    });
    let child = data.add_project(Project {
        title: "Rust".into(),
        parent: Some(root),
        ..Project::default()
    });
    let mut snippet = Snippet {
        title: "Grouped journal".into(),
        body: "git log --oneline".into(),
        project: Some(child),
        tags: parse_tags("Home, CLI"),
        status: Status::Ready,
        ..Snippet::default()
    };
    let expected = data.add_snippet(snippet.clone());
    snippet.archived = true;
    let archived = data.add_snippet(snippet);
    let mut filter = Filter {
        context: Some(0),
        project: Some(root),
        title: "GJ".into(),
        content: "git one".into(),
        tags: parse_tags("cli"),
        status: Some(Status::Ready),
        sort: Sort::Recent,
        ..Filter::default()
    };
    assert_eq!(filter.snippets(&data), [expected]);
    filter.archived = true;
    assert_eq!(filter.snippets(&data), [archived]);
    filter.context = Some(1);
    assert!(filter.snippets(&data).is_empty());
}
