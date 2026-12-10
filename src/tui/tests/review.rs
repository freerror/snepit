use super::*;
use anyhow::Context;
use snepit::model::Snippet;

#[test]
fn second_session_cannot_open_while_first_has_unsaved_editor_work() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut first = App::new(Vault::init(&path, fixture_key())?);
    press(&mut first, "a");
    first.paste("Unsaved title");
    let err = open(&path).err().context("second session must not open")?;
    assert!(
        err.to_string().contains("other") && err.to_string().contains("session"),
        "{err:#}"
    );
    save(&mut first);
    drop(first);
    let second = open(&path)?;
    assert_eq!(second.snippet().unwrap().title, "Unsaved title");
    Ok(())
}

#[test]
fn changing_title_preserves_untouched_body_and_notes_exactly() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut vault = Vault::init(&path, fixture_key())?;
    let body = "first\r\n\x1b[31msecond\0\t\r\n";
    let notes = "notes\r\n\u{85}tail";
    vault.update(|data| {
        data.add_snippet(Snippet {
            title: "Original".into(),
            body: body.into(),
            notes: notes.into(),
            ..Snippet::default()
        });
        Ok(())
    })?;
    let mut app = App::new(vault);
    press(&mut app, "edi");
    app.paste("Renamed");
    save(&mut app);
    drop(app);
    let app = open(&path)?;
    let saved = app.snippet().unwrap();
    assert_eq!(saved.title, "Renamed");
    assert_eq!(saved.body.as_bytes(), body.as_bytes());
    assert_eq!(saved.notes.as_bytes(), notes.as_bytes());
    Ok(())
}

#[test]
fn cold_history_does_not_block_first_frame_or_edits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    seed_history(&path)?;
    if path.join("snepit-history.db").exists() {
        std::fs::remove_file(path.join("snepit-history.db"))?;
    }
    let mut app = open(&path)?;
    let mut terminal = Terminal::new(TestBackend::new(100, 28))?;
    terminal.draw(|frame| view::draw(frame, &mut app))?;
    assert!(!app.history_loading());
    assert_eq!(app.displayed_versions().count(), 0);
    assert!(!path.join("snepit-history.db").exists());
    assert!(app.snippet().is_some());

    app.start_history();
    assert!(app.history_loading());
    press(&mut app, "edi");
    app.paste("Edited while loading");
    save(&mut app);
    // The job pinned the old tip; accepting it cannot hide the newly saved revision.
    app.finish_history();
    assert_eq!(app.displayed_versions().count(), 0);
    app.start_history();
    app.finish_history();
    assert_eq!(app.displayed_versions().count(), 18);
    assert_eq!(app.displayed_versions().next().unwrap().action, "Updated");
    Ok(())
}

fn seed_history(path: &Path) -> Result<()> {
    let mut vault = Vault::init(path, fixture_key())?;
    let id = vault.update(|data| {
        Ok(data.add_snippet(Snippet {
            title: "History".into(),
            ..Snippet::default()
        }))
    })?;
    for step in 0..32 {
        vault.update(|data| {
            if step % 2 == 0 {
                data.scratch = step.to_string();
            } else {
                data.snippets.get_mut(&id).unwrap().body = step.to_string();
            }
            Ok(())
        })?;
    }
    Ok(())
}
