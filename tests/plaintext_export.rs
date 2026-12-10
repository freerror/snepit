#![cfg(any(windows, target_os = "linux"))]

use anyhow::Result;
use git2::Repository;
use snepit::{
    Vault,
    model::{Draft, Project, Snippet},
};
use std::{fs, path::Path};

#[cfg(windows)]
#[path = "support/windows_acl.rs"]
mod windows_acl;

#[test]
fn exports_only_the_current_saved_snapshot_without_overwriting() -> Result<()> {
    let temp = tempfile::tempdir()?;
    #[cfg(windows)]
    windows_acl::fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    let path = temp.path().join("vault.git");
    let dest = temp.path().join("plain repo");
    let mut vault = Vault::init(&path, String::from("only a test passphrase").into())?;
    let body = "before {% include \"4\" %}\r\nafter\n";
    let (project, id) = vault.update(|c| {
        let project = c.add_project(Project {
            title: "Examples".into(),
            ..Default::default()
        });
        let id = c.add_snippet(Snippet {
            title: "../../unsafe".into(),
            project: Some(project),
            body: "old secret".into(),
            ..Default::default()
        });
        Ok((project, id))
    })?;
    vault.update(|c| {
        let s = c.snippets.get_mut(&id).unwrap();
        s.body = body.into();
        s.expand_on_copy = true;
        s.archived = true;
        c.scratch = "private scratch".into();
        c.draft = Some(Draft::Snippet(
            None,
            Snippet {
                body: "private draft".into(),
                ..Default::default()
            },
        ));
        Ok(())
    })?;
    assert!(vault.export_plaintext(&path.join("inside")).is_err());
    vault.export_plaintext(&dest)?;
    check_repository(&dest, id, project, body)?;
    fs::write(dest.join("keep"), "untouched")?;
    assert!(vault.export_plaintext(&dest).is_err());
    assert_eq!(fs::read_to_string(dest.join("keep"))?, "untouched");
    assert_eq!(fs::read_dir(temp.path())?.count(), 2);
    Ok(())
}

fn check_repository(
    dest: &Path,
    id: snepit::model::Id,
    project: snepit::model::Id,
    body: &str,
) -> Result<()> {
    let repo = Repository::open(dest)?;
    assert!(!repo.is_bare());
    assert!(repo.remotes()?.is_empty());
    assert!(repo.statuses(None)?.is_empty());
    let commit = repo.head()?.peel_to_commit()?;
    assert_eq!(commit.parent_count(), 0);
    let tree = commit.tree()?;
    let source = format!("snippets/{id}.txt");
    assert_eq!(fs::read(dest.join(&source))?, body.as_bytes());
    assert_eq!(
        repo.find_blob(tree.get_path(Path::new(&source))?.id())?
            .content(),
        body.as_bytes()
    );
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(dest.join(format!("snippets/{id}.json")))?)?;
    assert_eq!(meta["title"], "../../unsafe");
    assert_eq!(meta["project"], project.to_string());
    assert_eq!(meta["expand_on_copy"], true);
    assert_eq!(meta["archived"], true);
    let index = repo.index()?;
    assert_eq!(index.len(), 5);
    for entry in index.iter() {
        let blob = repo.find_blob(entry.id)?;
        let contents = std::str::from_utf8(blob.content())?;
        for excluded in ["old secret", "private scratch", "private draft"] {
            assert!(!contents.contains(excluded));
        }
    }
    Ok(())
}
