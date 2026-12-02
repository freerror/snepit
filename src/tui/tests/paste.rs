use super::*;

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
