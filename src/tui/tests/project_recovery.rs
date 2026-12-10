use super::*;
use snepit::model::{Draft, Id, Project, Snippet};

fn project(title: &str, parent: Option<Id>) -> Project {
    Project {
        title: title.into(),
        parent,
        ..Default::default()
    }
}

fn snippet(title: &str, project: Option<Id>) -> Snippet {
    Snippet {
        title: title.into(),
        project,
        body: format!("{title}\r\n\tcode\n"),
        notes: "notes".into(),
        status: Status::Ready,
        ..Default::default()
    }
}

#[test]
fn manager_deletes_selected_subtree_and_recovers_after_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut vault = Vault::init(&path, fixture_key())?;
    let (root, child, direct, nested, other) = vault.update(|data| {
        let root = data.add_project(project("Tools", None));
        let child = data.add_project(project("Build", Some(root)));
        let direct = data.add_snippet(snippet("Run", Some(root)));
        let nested = data.add_snippet(snippet("Compile", Some(child)));
        let sibling = data.add_project(project("Zoo", None));
        let other = data.add_snippet(snippet("Unrelated", Some(sibling)));
        Ok((root, child, direct, nested, other))
    })?;
    vault.update(|data| {
        data.projects.get_mut(&child).unwrap().archived = true;
        data.snippets.get_mut(&nested).unwrap().archived = true;
        Ok(())
    })?;
    let before = vault.history(nested)?[0].hash();
    let mut app = App::new(vault);
    app.select_snippet(other);
    // D on "All projects" must not fall back to the focused snippet.
    press(&mut app, "wD");
    assert!(matches!(app.modal, Some(Modal::Picker(_))));
    press(&mut app, "jD");
    assert!(matches!(&app.modal, Some(Modal::Confirm(path, _)) if path == "Tools"));
    press(&mut app, "n");
    assert!(app.data().projects.contains_key(&root));
    assert_eq!(app.vault.deleted_projects().count(), 0);
    press(&mut app, "wjDy");
    assert!(!app.data().projects.contains_key(&root));
    assert!(!app.data().projects.contains_key(&child));
    assert_eq!(
        app.data()
            .project_path(app.data().snippets[&other].project.unwrap()),
        "Zoo"
    );
    assert_eq!(
        app.data().snippets.keys().copied().collect::<Vec<_>>(),
        [other]
    );
    assert_eq!(app.vault.history(nested)?[0].action, "Deleted");
    drop(app);

    let mut app = open(&path)?;
    app.vault.update(|data| {
        data.snippets.get_mut(&other).unwrap().body = "later edit".into();
        data.scratch = "later workspace".into();
        Ok(())
    })?;
    press(&mut app, "wR");
    key(&mut app, K::Enter);
    press(&mut app, "n");
    assert!(!app.data().projects.contains_key(&root));
    press(&mut app, "wR");
    key(&mut app, K::Enter);
    press(&mut app, "y");
    assert!(app.modal.is_none(), "{}", app.notice);
    drop(app);
    let app = open(&path)?;
    assert_eq!(app.data().project_path(child), "Tools / Build");
    assert!(app.data().projects[&child].archived && app.data().snippets[&nested].archived);
    assert_eq!(app.data().snippets[&direct].project, Some(root));
    assert_eq!(app.data().snippets[&nested].project, Some(child));
    assert_eq!(app.data().snippets[&nested].body, "Compile\r\n\tcode\n");
    assert_eq!(app.data().snippets[&nested].notes, "notes");
    assert_eq!(app.data().snippets[&nested].status, Status::Ready);
    assert_eq!(app.data().snippets[&other].body, "later edit");
    assert_eq!(app.data().scratch, "later workspace");
    assert_eq!(app.vault.deleted_projects().count(), 0);
    let history = app.vault.history(nested)?;
    assert_eq!(history[0].action, "Restored version");
    assert_eq!(history[1].action, "Deleted");
    assert_eq!(history[2].hash(), before);
    Ok(())
}

#[test]
fn long_project_path_cannot_hide_delete_warning_or_keys() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut vault = Vault::init(&temp.path().join("vault"), fixture_key())?;
    vault.update(|data| {
        let parent = data.add_project(project(&"長い親".repeat(70), None));
        data.add_project(project("Selected leaf", Some(parent)));
        Ok(())
    })?;
    let mut app = App::new(vault);
    press(&mut app, "wGD");
    let mut terminal = Terminal::new(TestBackend::new(60, 20))?;
    let frame = terminal.draw(|f| view::draw(f, &mut app))?;
    let rows: Vec<String> = frame
        .buffer
        .content()
        .chunks(60)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect())
        .collect();
    let warning = rows
        .iter()
        .position(|row| row.contains("Delete project and ALL its subprojects and snippets?"))
        .expect("cascade warning visible");
    assert!(rows[warning + 1].contains('…') && rows[warning + 1].contains(" / Selected leaf"));
    assert!(rows[warning + 2].contains("Recover with w then R"));
    assert!(rows[warning + 4].contains("[y] confirm   [Esc/n] cancel"));
    Ok(())
}

#[test]
fn recovery_preserves_draft_and_parent_guards_and_session_undo() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault");
    let mut vault = Vault::init(&path, fixture_key())?;
    let (root, child) = vault.update(|data| {
        let root = data.add_project(project("One", None));
        let child = data.add_project(project("Two", Some(root)));
        data.draft = Some(Draft::Snippet(None, snippet("Unfinished", Some(child))));
        Ok((root, child))
    })?;
    assert!(
        vault
            .delete_project(root)
            .unwrap_err()
            .to_string()
            .contains("parked draft")
    );
    assert_eq!(vault.deleted_projects().count(), 0);
    vault.update(|data| {
        data.draft = None;
        Ok(())
    })?;
    vault.delete_project(child)?;
    let bypass = vault.update(|data| {
        data.projects.remove(&root);
        Ok(())
    });
    assert!(
        bypass
            .unwrap_err()
            .to_string()
            .contains("Vault::delete_project")
    );
    vault.delete_project(root)?;
    drop(vault);
    let mut vault = Vault::open(&path, fixture_key())?;
    assert_eq!(
        vault
            .deleted_projects()
            .collect::<std::collections::BTreeMap<_, _>>(),
        [(root, "One"), (child, "One / Two")].into()
    );
    assert!(
        vault
            .recover_project(child)
            .unwrap_err()
            .to_string()
            .contains("parent project first")
    );
    vault.recover_project(root)?;
    vault.recover_project(child)?;
    vault.undo()?;
    assert_eq!(
        vault.deleted_projects().collect::<Vec<_>>(),
        [(child, "One / Two")]
    );
    vault.redo()?;
    assert_eq!(vault.collection().project_path(child), "One / Two");
    assert_eq!(vault.deleted_projects().count(), 0);
    Ok(())
}
