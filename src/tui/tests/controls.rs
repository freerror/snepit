use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;

fn select_all(app: &mut App) {
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL));
}

#[test]
fn select_all_replaces_only_the_focused_field() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_snippet(&mut app, "original", "α\n\n\t東京\n");
    press(&mut app, "ei");
    select_all(&mut app);
    press(&mut app, "renamed");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    select_all(&mut app);
    app.paste("one\n\ttwo\n");
    select_all(&mut app);
    key(&mut app, K::Tab);
    key(&mut app, K::BackTab);
    press(&mut app, "!"); // Leaving the field canceled the second selection.
    save(&mut app);
    let snippet = app.snippet().unwrap();
    assert_eq!(snippet.title, "renamed");
    assert_eq!(snippet.body, "one\n\ttwo\n!");
    Ok(())
}

#[test]
fn wheel_navigation_after_select_all_inserts_paste_at_the_new_cursor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "aiTitle");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    app.paste("one\ntwo\nend");
    select_all(&mut app);
    let mut terminal = Terminal::new(TestBackend::new(60, 20))?;
    terminal.draw(|f| view::draw(f, &mut app))?;
    let Some(Modal::Editor(editor)) = &app.modal else {
        panic!("expected editor")
    };
    let field = editor.fields[editor.index].rect;
    mouse(
        &mut app,
        Position::new(field.x + 1, field.y + 1),
        MouseEventKind::ScrollUp,
    );
    app.paste("!");
    save(&mut app);
    assert_eq!(app.snippet().unwrap().body, "one\ntwo!\nend");
    Ok(())
}

#[test]
fn select_all_includes_the_end_of_long_lines() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "aiTitle");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    app.paste(&"x".repeat(70_000));
    select_all(&mut app);
    key(&mut app, K::Backspace);
    save(&mut app);
    assert!(app.snippet().unwrap().body.is_empty());
    Ok(())
}

fn button(app: &mut App, width: u16) -> Result<Option<Position>> {
    let mut terminal = Terminal::new(TestBackend::new(width, 20))?;
    terminal.draw(|f| view::draw(f, app))?;
    // The backend sees only cells actually emitted, not cells under a wide glyph.
    let buffer = terminal.backend().buffer();
    for y in 0..20 {
        for x in 0..width.saturating_sub(5) {
            if "[Copy]"
                .chars()
                .enumerate()
                .all(|(i, c)| buffer[(x + i as u16, y)].symbol().starts_with(c))
            {
                return Ok(Some(Position::new(x, y)));
            }
        }
    }
    Ok(None)
}

fn mouse(app: &mut App, pos: Position, kind: MouseEventKind) {
    app.mouse(MouseEvent {
        kind,
        column: pos.x,
        row: pos.y,
        modifiers: M::NONE,
    });
}

#[test]
fn snippets_button_only_copies_on_a_visible_left_click() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    assert_eq!(button(&mut app, 60)?, None);
    let body = "\tα \n\n東京\n";
    create_snippet(&mut app, "Example", body);
    let pos = button(&mut app, 60)?.unwrap();
    assert_eq!(pos, Position::new(app.lists[1].right() - 7, app.lists[1].y));
    let click = MouseEventKind::Down(MouseButton::Left);
    mouse(&mut app, Position::new(pos.x - 1, pos.y), click);
    mouse(&mut app, pos, MouseEventKind::Up(MouseButton::Left));
    assert!(app.clipboard.is_none());
    mouse(&mut app, Position::new(pos.x + 5, pos.y), click);
    assert_eq!(app.clipboard.take().as_deref(), Some(body));
    assert_eq!(app.copied.as_ref().unwrap().title, "Example");
    press(&mut app, "e");
    assert_eq!(button(&mut app, 60)?, None);
    mouse(&mut app, pos, click);
    assert!(app.clipboard.is_none());
    Ok(())
}

#[test]
fn preview_button_copies_its_original_body_not_the_current_snippet() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_snippet(&mut app, "Example", "new body");
    let body = "old\r\n\tbody\n";
    // At width 60 a full-width glyph would straddle the opening '[' without clipping.
    app.modal = Some(Modal::preview(&"界".repeat(64), body.into()));
    for width in [60, 100] {
        let pos = button(&mut app, width)?.unwrap();
        assert_eq!(pos.x, width - 9);
        mouse(&mut app, pos, MouseEventKind::Down(MouseButton::Left));
        assert_eq!(app.clipboard.take().as_deref(), Some(body));
        assert!(matches!(app.modal, Some(Modal::Preview(_))));
    }
    assert_eq!(button(&mut app, 50)?, None);
    Ok(())
}
