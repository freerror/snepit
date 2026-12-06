mod gesture_edges;

use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::{buffer::Buffer, layout::Position};

#[test]
fn add_on_sidebar_rows_without_a_project_still_captures_snippets() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    // With no projects, the final sidebar row is “All projects”.
    for (keys, title) in [("hG", "From all projects"), ("hggj", "From a context")] {
        press(&mut app, keys);
        create_snippet(&mut app, title, "body");
        assert_eq!(app.snippet().unwrap().title, title);
    }
    assert!(app.data().projects.is_empty());
    Ok(())
}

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
fn wheel_after_select_all_preserves_the_selection() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "aTitle");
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
        terminal.backend().buffer(),
        Position::new(field.x + 1, field.y + 1),
        MouseEventKind::ScrollUp,
    );
    app.paste("!");
    save(&mut app);
    assert_eq!(app.snippet().unwrap().body, "!");
    Ok(())
}

#[test]
fn select_all_includes_the_end_of_long_lines() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "aTitle");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    app.paste(&"x".repeat(70_000));
    select_all(&mut app);
    key(&mut app, K::Backspace);
    save(&mut app);
    assert!(app.snippet().unwrap().body.is_empty());
    Ok(())
}

fn screen(app: &mut App, width: u16) -> Result<Buffer> {
    let mut terminal = Terminal::new(TestBackend::new(width, 20))?;
    terminal.draw(|f| view::draw(f, app))?;
    // The backend sees only cells actually emitted, not cells under a wide glyph.
    Ok(terminal.backend().buffer().clone())
}

#[test]
fn themes_and_copy_flash_leave_terminal_hit_targets_intact() -> Result<()> {
    use ratatui::style::{Color, Modifier};
    use snepit::appearance::{Mode, Scheme, THEMES};
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_snippet(&mut app, "Example", "text");
    let mut terminal = Terminal::new(TestBackend::new(60, 20))?;
    let standard = screen(&mut app, 60)?;
    let pos = button(&standard).unwrap();
    for scheme in Scheme::ALL {
        press(&mut app, "T");
        for mode in [Mode::Light, Mode::Dark] {
            app.theme_mode = mode;
            terminal.draw(|f| {
                view::draw(f, &mut app);
                super::super::appearance::copied(f, &app);
            })?;
            let buf = terminal.backend().buffer();
            assert!(matches!(buf[(0, 0)].bg, Color::Rgb(r,g,b) if r == g && g == b));
            assert_eq!(button(buf), Some(pos));
            assert_eq!(buf[pos].fg, Color::from(THEMES.accent(scheme, mode)));
            assert!(buf[pos].modifier.contains(Modifier::REVERSED));
            let center: String = (27..33).map(|x| buf[(x, 9)].symbol()).collect();
            assert_eq!(center, "Copied");
        }
    }
    press(&mut app, "T");
    assert_eq!(screen(&mut app, 60)?[(0, 0)].bg, standard[(0, 0)].bg);
    Ok(())
}

fn button(buffer: &Buffer) -> Option<Position> {
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width.saturating_sub(5) {
            if "[Copy]"
                .chars()
                .enumerate()
                .all(|(i, c)| buffer[(x + i as u16, y)].symbol().starts_with(c))
            {
                return Some(Position::new(x, y));
            }
        }
    }
    None
}

fn mouse(app: &mut App, screen: &Buffer, pos: Position, kind: MouseEventKind) -> bool {
    app.mouse(
        MouseEvent {
            kind,
            column: pos.x,
            row: pos.y,
            modifiers: M::NONE,
        },
        screen,
    )
}

#[test]
fn snippets_button_only_copies_on_a_visible_left_click() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    assert_eq!(button(&screen(&mut app, 60)?), None);
    let body = "\tα \n\n東京\n";
    create_snippet(&mut app, "Example", body);
    let buffer = screen(&mut app, 60)?;
    let pos = button(&buffer).unwrap();
    assert_eq!(pos, Position::new(app.lists[1].right() - 7, app.lists[1].y));
    let click = MouseEventKind::Down(MouseButton::Left);
    mouse(&mut app, &buffer, Position::new(pos.x - 1, pos.y), click);
    mouse(
        &mut app,
        &buffer,
        pos,
        MouseEventKind::Up(MouseButton::Left),
    );
    assert!(app.clipboard.is_none());
    mouse(&mut app, &buffer, Position::new(pos.x + 5, pos.y), click);
    assert_eq!(app.clipboard.take().as_deref(), Some(body));
    assert_eq!(app.copied.as_ref().unwrap().title, "Example");
    press(&mut app, "e");
    let buffer = screen(&mut app, 60)?;
    assert_eq!(button(&buffer), None);
    mouse(&mut app, &buffer, pos, click);
    assert!(app.clipboard.is_none());
    Ok(())
}

#[test]
fn only_a_left_click_selects_a_browser_or_picker_row() -> Result<()> {
    use MouseButton::*;
    use MouseEventKind::*;
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    let buffer = screen(&mut app, 60)?;
    let panel = app.lists[0];
    let row = Position::new(panel.x + 2, panel.y + 2);
    let old = app.left.selected();
    for kind in [
        Moved,
        ScrollDown,
        ScrollUp,
        Down(Right),
        Down(Middle),
        Drag(Right),
        Drag(Left),
        Up(Left),
    ] {
        assert!(!mouse(&mut app, &buffer, row, kind));
    }
    assert!(app.focus == Pane::Middle && app.clipboard.is_none());
    assert_eq!(app.left.selected(), old);
    let end = Position::new(row.x + 4, row.y);
    mouse(&mut app, &buffer, row, Down(Left));
    mouse(&mut app, &buffer, end, Drag(Left));
    mouse(&mut app, &buffer, end, Up(Left));
    assert!(app.clipboard.take().is_some());
    assert_eq!(app.filter.context, None);
    assert_eq!(app.left.selected(), old);
    mouse(&mut app, &buffer, row, Down(Left));
    mouse(&mut app, &buffer, row, Up(Left));
    assert!(app.focus == Pane::Left);
    assert_eq!(app.left.selected(), Some(1));
    assert_eq!(app.filter.context, Some(0));
    press(&mut app, "c");
    let buffer = screen(&mut app, 60)?;
    let items = app.pointer.regions[1];
    let row = Position::new(items.x, items.y + 2);
    mouse(&mut app, &buffer, row, Down(Left));
    mouse(&mut app, &buffer, row, Up(Left));
    assert!(matches!(&app.modal, Some(Modal::Picker(p)) if p.list.selected() == Some(2)));
    assert_eq!(app.filter.context, Some(0));
    Ok(())
}

#[test]
fn editor_click_positions_the_cursor_but_a_drag_only_copies() -> Result<()> {
    use MouseButton::Left;
    use MouseEventKind::*;
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "aTitle");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    app.paste("hidden\nlines\nabove\nここend");
    let buffer = screen(&mut app, 60)?;
    let Some(Modal::Editor(editor)) = &app.modal else {
        panic!("expected editor")
    };
    let field = &editor.fields[editor.index];
    let (top, _) = field.text.scroll_offset();
    assert!(top > 0);
    let x = field.rect.x + 1;
    let y = field.rect.y + 1 + (3 - top);
    let start = Position::new(x, y);
    let end = Position::new(x + 3, y);
    mouse(&mut app, &buffer, start, Down(Left));
    mouse(&mut app, &buffer, end, Drag(Left));
    mouse(&mut app, &buffer, end, Up(Left));
    assert_eq!(app.clipboard.take().as_deref(), Some("ここ"));
    app.paste("!"); // drag did not move the edit cursor or select text for replacement
    let buffer = screen(&mut app, 60)?;
    let after_wide = Position::new(x + 4, y);
    mouse(&mut app, &buffer, after_wide, Down(Left));
    mouse(&mut app, &buffer, after_wide, Up(Left));
    app.paste("|");
    save(&mut app);
    assert_eq!(
        app.snippet().unwrap().body,
        "hidden\nlines\nabove\nここ|end!"
    );
    Ok(())
}

#[test]
fn held_drag_highlights_and_copies_only_the_visible_range() -> Result<()> {
    use MouseButton::*;
    use MouseEventKind::*;
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    app.modal = Some(Modal::preview("Preview", "ab界\n next!".into()));
    let buffer = screen(&mut app, 60)?;
    let pane = app.pointer.regions[0];
    let start = Position::new(pane.x + 3, pane.y); // second cell of 界
    let end = Position::new(pane.x + 2, pane.y + 1);
    mouse(&mut app, &buffer, end, Down(Left));
    assert!(mouse(&mut app, &buffer, start, Drag(Left)));
    assert!(!mouse(&mut app, &buffer, end, Moved));
    assert!(app.clipboard.is_none());
    let highlighted = screen(&mut app, 60)?;
    assert_eq!(
        highlighted[(pane.x + 2, pane.y)].bg,
        ratatui::style::Color::Blue
    );
    mouse(&mut app, &highlighted, start, Up(Left));
    assert_eq!(app.clipboard.take().as_deref(), Some("界\n ne"));
    assert!(!mouse(&mut app, &buffer, end, Drag(Left)));
    assert!(!mouse(&mut app, &buffer, end, Up(Left)));
    mouse(&mut app, &buffer, start, Down(Left));
    key(&mut app, K::Esc);
    assert!(!mouse(&mut app, &buffer, end, Up(Left)));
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
        let buffer = screen(&mut app, width)?;
        let pos = button(&buffer).unwrap();
        assert_eq!(pos.x, width - 9);
        mouse(
            &mut app,
            &buffer,
            pos,
            MouseEventKind::Down(MouseButton::Left),
        );
        assert_eq!(app.clipboard.take().as_deref(), Some(body));
        assert!(matches!(app.modal, Some(Modal::Preview(_))));
    }
    assert_eq!(button(&screen(&mut app, 50)?), None);
    Ok(())
}
