use super::*;
use crate::model::{Project, Snippet};
use anyhow::Result;

fn vault() -> Result<(tempfile::TempDir, Vault)> {
    let temp = tempfile::tempdir()?;
    let vault = Vault::init(
        &temp.path().join("vault.git"),
        String::from("browser fixture passphrase").into(),
    )?;
    Ok((temp, vault))
}

fn project(data: &mut Collection, title: &str, parent: Option<Id>) -> Id {
    data.add_project(Project {
        title: title.into(),
        parent,
        ..Default::default()
    })
}

#[test]
fn scoped_lists_reuse_results_but_follow_filter_changes_and_commits() -> Result<()> {
    let (_temp, mut vault) = vault()?;
    let (mut root, mut child) = (0, 0);
    vault.update(|data| {
        root = project(data, "Parent", None);
        child = project(data, "Child", Some(root));
        for (project, archived) in [
            (Some(child), false),
            (Some(child), true),
            (None, false),
            (Some(root), false),
        ] {
            data.add_snippet(Snippet {
                title: "Sample".into(),
                project,
                archived,
                ..Default::default()
            });
        }
        Ok(())
    })?;
    let mut browser = Browser::default();
    let mut filter = Filter::default();
    let sidebar = browser.projects(&vault, &filter, "");
    filter.project = Some(root);
    let list = browser.snippets(&vault, &filter);
    assert_eq!(list.len(), 2);
    assert!(Rc::ptr_eq(&list, &browser.snippets(&vault, &filter)));
    assert!(Rc::ptr_eq(&sidebar, &browser.projects(&vault, &filter, "")));
    assert_eq!(
        browser.projects(&vault, &filter, "child").as_ref(),
        &[(child, "Parent / Child".into())]
    );
    for archived in [false, true] {
        filter.archived = archived;
        for sort in [Sort::Name, Sort::Recent] {
            filter.sort = sort;
            for project in [None, Some(child), Some(root)] {
                filter.project = project;
                assert_eq!(
                    browser.snippets(&vault, &filter).as_ref(),
                    filter.snippets(vault.collection())
                );
            }
        }
    }
    filter.archived = false;
    filter.title = "missing".into();
    assert!(browser.snippets(&vault, &filter).is_empty());
    filter.title.clear();
    assert_eq!(browser.snippets(&vault, &filter).len(), 2);
    vault.update(|data| {
        data.projects.get_mut(&child).unwrap().parent = None;
        Ok(())
    })?;
    assert_eq!(browser.snippets(&vault, &filter).len(), 1);
    assert_eq!(
        browser.projects(&vault, &filter, "child").as_ref(),
        &[(child, "Child".into())]
    );
    vault.undo()?;
    assert_eq!(browser.snippets(&vault, &filter).len(), 2);
    Ok(())
}

#[test]
#[ignore = "synthetic project-switch timing; run with --ignored --nocapture"]
fn project_switch_timing() -> Result<()> {
    let (_temp, mut vault) = vault()?;
    let mut projects = Vec::new();
    vault.update(|data| {
        for i in 0..128 {
            let id = project(data, &format!("Project {i}"), None);
            projects.push(id);
            for n in 0..64 {
                data.add_snippet(Snippet {
                    title: format!("Snippet {n}"),
                    project: Some(id),
                    ..Default::default()
                });
            }
        }
        Ok(())
    })?;
    let mut filter = Filter::default();
    let start = std::time::Instant::now();
    let expected: Vec<_> = projects
        .iter()
        .map(|id| {
            filter.project = Some(*id);
            filter.snippets(vault.collection())
        })
        .collect();
    let scan = start.elapsed();
    let start = std::time::Instant::now();
    let mut browser = Browser::default();
    for (id, expected) in projects.into_iter().zip(expected) {
        filter.project = Some(id);
        assert_eq!(browser.snippets(&vault, &filter).as_ref(), expected);
    }
    eprintln!(
        "128 switches, 8192 snippets: scan {scan:?}, indexed {:?} (includes index build)",
        start.elapsed()
    );
    Ok(())
}
