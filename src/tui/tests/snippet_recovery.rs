use super::*;
use snepit::model::{Draft, Project, Snippet};

#[test]
fn bulk_delete_is_atomic_and_undo_restores_the_batch() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    for title in ["One", "Two", "Three"] {
        create_snippet(&mut app, title, "body");
    }
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL));
    let keep = app.selected_snippet()?;
    press(&mut app, "bBn");
    assert_eq!((app.marks.count(), app.data().snippets.len()), (2, 3));
    let id = app.marks.ids().last().unwrap();
    app.vault.update(|c| {
        c.draft = Some(Draft::Snippet(Some(id), c.snippets[&id].clone()));
        Ok(())
    })?;
    press(&mut app, "Dy");
    assert!(app.notice.contains("parked draft"));
    assert_eq!(app.data().snippets.len(), 3);
    key(&mut app, K::Esc);
    app.vault.update(|c| {
        c.draft = None;
        Ok(())
    })?;
    press(&mut app, "By");
    assert_eq!(app.snippets, vec![keep]);
    assert_eq!(app.marks.count(), 0);
    press(&mut app, "u");
    assert_eq!(app.snippets.len(), 3);
    Ok(())
}

#[test]
fn recover_last_snippet_after_restart_without_reverting_workspace() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut app = App::new(Vault::init(&path, fixture_key())?);
    create_project(&mut app, "Tools");
    press(&mut app, "wG");
    key(&mut app, K::Enter);
    create_snippet(&mut app, "Original", "first");
    let id = app.snippet_id().unwrap();
    app.vault.update(|data| {
        let item = data.snippets.get_mut(&id).unwrap();
        item.title = "Renamed".into();
        item.body = "last\r\n\tversion".into();
        item.notes = "my notes\nline two".into();
        item.status = Status::Ready;
        item.tags.insert("work".into());
        Ok(())
    })?;
    press(&mut app, "ryC"); // Archive, show archived items, then delete.
    let expected = app.snippet().unwrap().clone();
    press(&mut app, "Dy");
    app.vault.update(|data| {
        data.scratch = "later scratch".into();
        data.draft = Some(Draft::Snippet(None, Snippet::default()));
        Ok(())
    })?;
    drop(app);

    let mut app = open(&path)?;
    press(&mut app, "R");
    assert!(app.history_loading() && app.snippet_id().is_none());
    app.finish_history();
    assert!(
        matches!(&app.modal, Some(Modal::Picker(p)) if p.choices[0].0 == format!("Renamed (#{id})"))
    );
    key(&mut app, K::Enter);
    press(&mut app, "n");
    assert!(app.data().snippets.is_empty());
    press(&mut app, "R");
    key(&mut app, K::Enter);
    press(&mut app, "y");
    assert!(app.modal.is_none(), "{}", app.notice);
    assert!(app.notice.contains("recovered") && app.notice.contains("; C for archived"));
    assert!(app.snippet_id().is_none());
    press(&mut app, "C");
    assert_eq!(app.snippet_id(), Some(id));
    assert_eq!(app.vault.history(id)?[0].action, "Restored version");
    drop(app);

    let app = open(&path)?;
    let saved = &app.data().snippets[&id];
    assert_eq!(
        *saved,
        Snippet {
            modified: saved.modified,
            ..expected
        }
    );
    assert_eq!(app.data().scratch, "later scratch");
    assert_eq!(
        app.data().draft,
        Some(Draft::Snippet(None, Snippet::default()))
    );
    Ok(())
}

#[test]
fn recovery_targets_only_the_selection_and_never_overwrites_live_items() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    for title in ["First", "Second"] {
        create_snippet(&mut app, title, "old");
        press(&mut app, "Dy");
    }
    create_snippet(&mut app, "Unrelated", "keep");
    press(&mut app, "R");
    app.finish_history();
    press(&mut app, "/");
    app.paste("Second");
    key(&mut app, K::Enter); // Finish filtering, then select the matching row.
    key(&mut app, K::Enter);
    press(&mut app, "y");
    let id = app.snippet_id().unwrap();
    assert_eq!(app.snippet().unwrap().title, "Second");
    assert!(app.vault.recover_snippet(id).is_err());
    app.vault.update(|data| {
        data.snippets.get_mut(&id).unwrap().body = "new".into();
        Ok(())
    })?;
    press(&mut app, "Dy");
    app.vault.recover_snippet(id)?;
    assert_eq!(app.data().snippets[&id].body, "new");
    assert!(
        app.data()
            .snippets
            .values()
            .any(|s| s.title == "Unrelated" && s.body == "keep")
    );
    let deleted: Vec<_> = app.vault.cached_deleted_snippets().unwrap().collect();
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].1, "First");
    Ok(())
}

#[test]
fn leaving_a_cold_recovery_list_does_not_interrupt_the_next_editor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    drop(Vault::init(&path, fixture_key())?);
    let mut app = open(&path)?;
    press(&mut app, "R");
    key(&mut app, K::Esc);
    press(&mut app, "a");
    app.finish_history();
    assert!(matches!(app.modal, Some(Modal::Editor(_))));
    app.paste("First");
    save(&mut app);
    press(&mut app, "R");
    assert!(app.modal.is_none() && app.notice.contains("No deleted snippets"));
    Ok(())
}

#[test]
fn undone_project_creation_offers_confirmed_unfiled_recovery_after_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut app = App::new(Vault::init(&path, fixture_key())?);
    create_project(&mut app, "Tools");
    press(&mut app, "wG");
    key(&mut app, K::Enter);
    create_snippet(&mut app, "Build", "make test");
    let id = app.snippet_id().unwrap();
    assert!(app.data().snippets[&id].project.is_some());
    press(&mut app, "uu");
    drop(app);

    let mut app = open(&path)?;
    assert!(app.data().projects.is_empty() && app.vault.deleted_projects().count() == 0);
    press(&mut app, "R");
    app.finish_history();
    key(&mut app, K::Enter);
    assert!(matches!(&app.modal, Some(Modal::Confirm(message, _)) if message.contains("Unfiled")));
    press(&mut app, "n");
    assert!(app.vault.recover_snippet(id).is_err()); // No implicit reassignment.
    assert!(app.data().snippets.is_empty());
    press(&mut app, "R");
    key(&mut app, K::Enter);
    press(&mut app, "y");
    assert_eq!(app.snippet_id(), Some(id));
    drop(app);

    let app = open(&path)?;
    let saved = &app.data().snippets[&id];
    assert_eq!(saved.project, None);
    assert_eq!(saved.body, "make test");
    assert!(app.data().projects.is_empty());
    Ok(())
}

#[test]
fn missing_project_must_be_recovered_before_its_deleted_snippet() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut vault = Vault::init(&temp.path().join("vault.git"), fixture_key())?;
    let (root, project, id) = vault.update(|data| {
        let root = data.add_project(Project {
            title: "Root".into(),
            ..Project::default()
        });
        let project = data.add_project(Project {
            title: "Parent".into(),
            parent: Some(root),
            ..Project::default()
        });
        let id = data.add_snippet(Snippet {
            title: "Child".into(),
            project: Some(project),
            ..Snippet::default()
        });
        Ok((root, project, id))
    })?;
    vault.update(|data| {
        data.snippets.remove(&id);
        Ok(())
    })?;
    vault.delete_project(root)?; // Only the root is listed; its child is still recoverable.
    assert!(
        vault
            .recover_snippet(id)
            .unwrap_err()
            .to_string()
            .contains("w then R")
    );
    vault.recover_project(root)?;
    vault.recover_snippet(id)?;
    assert_eq!(vault.collection().snippets[&id].project, Some(project));
    assert_eq!(vault.cached_deleted_snippets().unwrap().count(), 0);
    Ok(())
}
