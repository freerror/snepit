use super::*;
use snepit::model::{Project, Snippet, parse_tags};

#[test]
fn fill_cancels_or_saves_one_literal_copy_after_review() -> Result<()> {
    let temp = tempfile::tempdir()?;
    #[cfg(windows)]
    windows_acl::fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    let mut vault = Vault::init(&temp.path().join("vault.git"), fixture_key())?;
    let body = "{% let who = input(\"Name\", true) %}\n{% let msg = input(\"Greeting\", false, \"Hello\") %}\n{{ msg }} {{ who }}";
    vault.update(|c| {
        let project = c.add_project(Project {
            title: "Work".into(),
            ..Default::default()
        });
        c.add_snippet(Snippet {
            title: "Greeting".into(),
            expand_on_copy: true,
            body: body.into(),
            project: Some(project),
            language: Some("text".into()),
            tags: parse_tags("test"),
            ..Default::default()
        });
        Ok(())
    })?;
    let mut app = App::new(vault);
    let source = app.selected_snippet()?;
    press(&mut app, "y");
    key(&mut app, K::Esc);
    assert!(app.clipboard.is_none() && app.modal.is_none());
    for save in [false, true] {
        app.copy_visible()?; // same action as the list's [Copy] button
        key(&mut app, K::Enter);
        assert!(app.notice.contains("required"));
        app.paste("{{ now }}");
        key(&mut app, K::Enter);
        key(&mut app, K::Enter); // accept the optional input's default
        app.key(KeyEvent::new_with_kind(
            K::Enter,
            M::NONE,
            crossterm::event::KeyEventKind::Repeat,
        ));
        assert!(matches!(app.modal, Some(Modal::Fill(_))));
        let mut term = Terminal::new(TestBackend::new(80, 24))?;
        term.draw(|frame| view::draw(frame, &mut app))?;
        let visible: String = term
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(visible.contains("Hello {{ now }}") && visible.contains("Greeting — "));
        assert_eq!(app.data().snippets.len(), 1);
        assert!(app.clipboard.is_none() && app.copied.is_none());
        if save {
            app.paste("My result"); // replace preselected timestamped title
            key(&mut app, K::Enter);
        } else {
            key(&mut app, K::Esc);
            assert!(app.clipboard.is_none() && app.data().draft.is_none());
        }
        assert!(app.modal.is_none(), "{}", app.notice);
    }
    let original = &app.data().snippets[&source];
    assert_eq!(original.body, body);
    let result = app.snippet().unwrap();
    assert_eq!(result.title, "My result");
    assert_eq!(result.body, "Hello {{ now }}");
    assert!(!result.expand_on_copy);
    assert_eq!(
        (result.project, &result.language, &result.tags),
        (original.project, &original.language, &original.tags)
    );
    assert_eq!(app.clipboard.as_deref(), Some(result.body.as_str()));
    assert_eq!(app.copied.as_ref(), Some(original));
    Ok(())
}

#[test]
fn explicit_fill_refuses_oversized_clipboard_before_writing() -> Result<()> {
    let temp = tempfile::tempdir()?;
    #[cfg(windows)]
    windows_acl::fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    let mut vault = Vault::init(&temp.path().join("vault.git"), fixture_key())?;
    vault.update(|c| {
        c.add_snippet(Snippet {
            title: "Large".into(),
            expand_on_copy: true,
            body: "a".repeat(crate::tui::CLIPBOARD_LIMIT + 1),
            ..Default::default()
        });
        Ok(())
    })?;
    let mut app = App::new(vault);
    press(&mut app, "F");
    key(&mut app, K::Enter);
    assert!(matches!(app.modal, Some(Modal::Fill(_))));
    assert!(app.notice.contains("nothing saved"));
    assert_eq!(app.data().snippets.len(), 1);
    assert!(app.clipboard.is_none());
    Ok(())
}
