use super::*;

#[test]
fn default_title_rejects_multiline_paste_without_changing_it() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "aiExample");
    for text in ["foo\rbar", "foo\nbar", "foo\r\nbar"] {
        app.paste(text);
        assert!(app.notice.contains("Content or Notes"));
    }
    save(&mut app);
    assert_eq!(app.snippet().unwrap().title, "Example");
    Ok(())
}

fn edit_stored_content(path: &Path, body: &str, notes: &str) -> Result<App> {
    let mut vault = Vault::init(path, fixture_key())?;
    vault.update(|data| {
        data.add_snippet(snepit::model::Snippet {
            title: "Example".into(),
            body: body.into(),
            notes: notes.into(),
            ..Default::default()
        });
        Ok(())
    })?;
    let mut app = App::new(vault);
    press(&mut app, "e");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    Ok(app)
}

#[test]
fn editing_stored_content_preserves_existing_line_endings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut app = edit_stored_content(&path, "one\rtwo", "first\r\nsecond")?;
    for _ in 0..2 {
        press(&mut app, "Gi");
        key(&mut app, K::End);
        app.paste("!\n");
        key(&mut app, K::Esc);
        key(&mut app, K::Tab);
    }
    save(&mut app);
    drop(app);
    let app = open(&path)?;
    let snippet = app.snippet().unwrap();
    assert_eq!(snippet.body, "one\rtwo!\r");
    assert_eq!(snippet.notes, "first\r\nsecond!\r\n");
    Ok(())
}

#[test]
fn mixed_endings_and_unrenderable_controls_are_read_only() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let body = "one\r\ntwo\nthree";
    let notes = "first\x1bsecond";
    let mut app = edit_stored_content(&path, body, notes)?;
    app.paste("!");
    assert!(app.notice.contains("Content is read-only"));
    key(&mut app, K::Tab);
    press(&mut app, "di!");
    assert!(app.notice.contains("Notes is read-only"));
    save(&mut app);
    drop(app);
    let app = open(&path)?;
    let snippet = app.snippet().unwrap();
    assert_eq!(snippet.body, body);
    assert_eq!(snippet.notes, notes);
    Ok(())
}

fn ctrl(app: &mut App, ch: char) {
    app.key(KeyEvent::new(K::Char(ch), M::CONTROL));
}

#[test]
fn multiline_paste_splices_at_cursor_and_survives_reopen() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut app = App::new(Vault::init(&path, fixture_key())?);
    create_snippet(&mut app, "Example", "αω");

    press(&mut app, "e");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    key(&mut app, K::Right);
    app.paste("\r\n\tλ  \r\rhelp q di\n");
    press(&mut app, "u");
    let Some(Modal::Editor(editor)) = &app.modal else {
        panic!("paste must not run commands or close the editor");
    };
    assert_eq!(editor.fields[2].value(), "αω");
    ctrl(&mut app, 'r');
    app.paste("part before control\x1b[31m");
    assert!(app.notice.contains("nothing inserted"));
    key(&mut app, K::Tab);
    press(&mut app, "i");
    app.paste("  notes\n\n\t東京 \r\n");
    ctrl(&mut app, 'j');
    save(&mut app);
    drop(app);

    let app = open(&path)?;
    let snippet = app.snippet().unwrap();
    assert_eq!(snippet.body, "α\n\tλ  \n\nhelp q di\nω");
    assert_eq!(snippet.notes, "  notes\n\n\t東京 \n\n");
    let history = app.vault.history(app.snippet_id().unwrap())?;
    assert_eq!(app.vault.version(&history[0])?.body, snippet.body);
    Ok(())
}
