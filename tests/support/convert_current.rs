use super::*;
use git2::{Repository, Signature};
use serde_json::{Value, json};
use snepit::model::{Draft, Snippet, Status};
use std::{collections::BTreeMap, fs};
#[path = "numeric_vault.rs"]
mod numeric_vault;
use numeric_vault::{KEY, install_old_objects};
#[path = "../../src/store/sql.rs"]
mod sql;

fn files(dir: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut result = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            result.extend(files(&path)?);
        } else {
            result.insert(path.clone(), fs::read(path)?);
        }
    }
    Ok(result)
}

#[test]
fn retargeting_a_checked_parent_alias_cannot_publish_inside_the_source() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let old = temp.path().join("old");
    let safe = temp.path().join("safe");
    let alias = temp.path().join("alias");
    fs::create_dir(&old)?;
    fs::create_dir(&safe)?;
    let link = |target: &str| -> Result<()> {
        #[cfg(windows)]
        ensure!(
            Command::new("cmd")
                .current_dir(temp.path())
                .args(["/d", "/c", "mklink", "/J", "alias", target])
                .output()?
                .status
                .success(),
            "create test junction"
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &alias)?;
        Ok(())
    };
    link("safe")?;
    let checked = checked_destination(&old.canonicalize()?, &alias.join("new.git"))?;
    #[cfg(windows)]
    fs::remove_dir(&alias)?;
    #[cfg(unix)]
    fs::remove_file(&alias)?;
    link("old")?;
    // Exercise the identity (rather than spelling) check on both platforms.
    assert!(checked_destination(&alias, &old.join("wrong.git")).is_err());
    Vault::init(&checked, Zeroizing::new(KEY.into()))?;
    assert!(safe.join("new.git").is_dir());
    assert!(old.read_dir()?.next().is_none());
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires mount --bind permission in a private mount namespace"]
fn rejects_bind_mounted_source_alias_before_staging() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let alias = temp.path().join("alias");
    fs::create_dir_all(source.join("subdir"))?;
    fs::create_dir(&alias)?;
    let source = source.canonicalize()?;
    for (mount, name, reason) in [
        (&source, "subdir/new.git", "outside the source"),
        (
            &source.join("subdir"),
            "new.git",
            "bind-mounted source subtree",
        ),
    ] {
        ensure!(
            Command::new("mount")
                .arg("--bind")
                .arg(mount)
                .arg(&alias)
                .status()?
                .success(),
            "bind mount"
        );
        let result = checked_destination(&source, &alias.join(name));
        ensure!(
            Command::new("umount").arg(&alias).status()?.success(),
            "unmount"
        );
        assert!(result.unwrap_err().to_string().contains(reason));
    }
    Ok(())
}

#[test]
fn project_draft_keeps_its_target_parent_and_edited_path() -> Result<()> {
    let project = |name, parent: Option<u64>| json!({"title":name, "parent":parent, "archived":false,"notes":"", "modified":0});
    let root = project("Root", None);
    let child = project("Child", Some(1));
    let c = remap(
        json!({"next_id":3,"projects":{"1":root,"2":child},"snippets":{},"contexts":[],"scratch":"","draft":{"Project":[2,child,"new path"]}}),
    )?;
    let Some(Draft::Project(Some(id), draft, path)) = c.draft else {
        panic!("missing draft")
    };
    assert_eq!(c.projects[&id], draft);
    assert_eq!(c.projects[&draft.parent.unwrap()].title, "Root");
    assert_eq!(path.as_deref(), Some("new path"));
    Ok(())
}

#[test]
fn convert_only_the_encrypted_tip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let old = temp.path().join("old.git");
    let new = temp.path().join("new.git");
    install_old_objects(&old)?;
    let secret = || Zeroizing::new(KEY.to_string());
    // The original snippet has two versions in the real fixture. Delete it at
    // the tip, replacing it with an archived template and its literal include.
    let mut c: Value = Vault::read_tip_collection(&old, KEY, temp.path())?;
    assert_eq!(c["snippets"]["1"]["body"], "second fixture body");
    let large = 9007199254740993u64;
    c["projects"] = json!({"2": {"title":"Root","notes":"notes","parent":null,"archived":true,"modified":12},
        large.to_string(): {"title":"Child","notes":"","parent":2,"archived":true,"modified":13}});
    let literal = Snippet {
        title: "Literal".into(),
        body: "{% include \"1\" %}".into(),
        modified: 9,
        ..Default::default()
    };
    let template = json!({"title":"Template","body":"é {% include \"004\" %}","expand_on_copy":true,"language":"rust","tags":["work"],"status":"Ready","project":large,"archived":true,"notes":"keep","modified":123});
    c["snippets"] = json!({"3":template,"4":literal});
    c["next_id"] = (large + 1).into();
    c["deleted_projects"] = json!({"5":{"path":"Gone","revision":"old"}});
    c["draft"] = json!({"Snippet":[3,template]});
    // The legacy renderer accepted ASCII digits only, not signed u64 spellings.
    let unfinished = " {# {% include \"4\" %} #} {% include \"+004\" %} include this: {{";
    c["draft"]["Snippet"][1]["body"] = format!("é {{% include \"004\" %}}{unfinished}").into();
    c["scratch"] = "scratch\r\n".into();
    let repo = Repository::open_bare(&old)?;
    let parent = repo.head()?.peel_to_commit()?;
    let snapshot = json!({"collection":c,"parent":parent.id().to_string(),"activity":{"1":"Deleted","3":"Added","4":"Added"}});
    let bytes = sql::seal(temp.path(), KEY, &snapshot)?;
    let mut tree = repo.treebuilder(None)?;
    tree.insert("vault.db", repo.blob(&bytes)?, 0o100644)?;
    let signer = Signature::now("fixture", "vault@localhost")?;
    repo.commit(
        Some("refs/heads/vault"),
        &signer,
        &signer,
        "fixture",
        &repo.find_tree(tree.write()?)?,
        &[&parent],
    )?;
    let original = files(&old)?;
    assert!(convert(&old, &old.join("nested"), secret()).is_err());
    assert!(convert(&old, &new, Zeroizing::new("incorrect passphrase".into())).is_err());
    assert!(!new.exists());
    convert(&old, &new, secret())?;
    assert!(convert(&old, &new, secret()).is_err());
    assert_eq!(files(&old)?, original);
    let open = || Vault::open(&new, secret());
    let mut vault = open()?;
    let data = vault.collection();
    let project = |name: &str| {
        *data
            .projects
            .iter()
            .find(|(_, p)| p.title == name)
            .unwrap()
            .0
    };
    let child = project("Child");
    assert_eq!(data.project_path(child), "Root / Child");
    assert!(data.projects[&child].archived);
    assert_eq!(data.projects[&child].modified, 13);
    assert_eq!(data.projects[&project("Root")].notes, "notes");
    assert_eq!(data.scratch, "scratch\r\n");
    assert_eq!(serde_json::to_value(&data.contexts)?, c["contexts"]);
    assert_eq!(data.snippets.len(), 2);
    let id = *data
        .snippets
        .iter()
        .find(|(_, s)| s.title == "Template")
        .unwrap()
        .0;
    let item = &data.snippets[&id];
    assert!(item.archived);
    assert_eq!(item.project, Some(child));
    assert_eq!(item.modified, 123);
    assert_eq!(item.notes, "keep");
    assert_eq!(item.language.as_deref(), Some("rust"));
    assert!(item.tags.contains("work"));
    assert_eq!(item.status, Status::Ready);
    let mut draft = item.clone();
    draft.body.push_str(unfinished);
    assert_eq!(data.draft, Some(Draft::Snippet(Some(id), draft)));
    assert_eq!(
        snepit::template::CopyMode::for_snippet(id, item).render(data, &item.body)?,
        "é {% include \"1\" %}"
    );
    for (&id, item) in &data.snippets {
        let history = vault.history(id)?;
        assert_eq!(history.len(), 1);
        assert_eq!(vault.version(&history[0])?, *item);
    }
    assert_eq!(vault.deleted_projects().count(), 0);
    assert_eq!(vault.cached_deleted_snippets().unwrap().count(), 0);
    let repo = Repository::open_bare(&new)?;
    let tip = repo.head()?.peel_to_commit()?;
    assert_eq!(tip.parent_count(), 0);
    let blob = repo.find_blob(tip.tree()?.get_name("vault.db").unwrap().id())?;
    let root: Value = sql::unseal(temp.path(), KEY, blob.content())?;
    assert!(root["parent"].is_null());
    assert!(root["collection"].get("deleted_projects").is_none());
    assert!(repo.find_commit(parent.id()).is_err());
    vault.update(|c| {
        c.snippets.get_mut(&id).unwrap().notes.push('!');
        Ok(())
    })?;
    drop(vault);
    let vault = open()?;
    let after = vault.history(id)?;
    assert_eq!(after.len(), 2);
    assert_eq!(vault.version(&after[0])?, vault.collection().snippets[&id]);
    assert_eq!(vault.version(&after[1])?.notes, "keep");
    Ok(())
}
