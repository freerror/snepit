use super::*;
use MouseButton::Left;
use MouseEventKind::{Down, Drag, Up};
use snepit::model::Snippet;

fn seed_snippets(path: &Path, count: usize) -> Result<()> {
    let mut vault = Vault::init(path, fixture_key())?;
    vault.update(|data| {
        for i in 0..count {
            data.add_snippet(Snippet {
                title: format!("Example {i}"),
                ..Snippet::default()
            });
        }
        Ok(())
    })?;
    Ok(())
}

#[test]
fn odd_height_snippets_list_does_not_hit_an_offscreen_item() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    seed_snippets(&path, 10)?;
    let mut app = open(&path)?;
    app.scratch_open = true; // leaves 11 rows for five complete items
    app.middle.select(Some(1));
    *app.middle.offset_mut() = 1;
    let buffer = screen(&mut app, 60)?;
    let panel = app.lists[1];
    let blank = Position::new(panel.x + 1, panel.bottom() - 2);
    let capacity = usize::from(panel.height - 2) / 2;
    let first = app.middle.offset();
    assert!(first + capacity < app.snippets.len());
    assert!((blank.x..panel.right() - 1).all(|x| buffer[(x, blank.y)].symbol() == " "));
    let last = Position::new(blank.x, blank.y - 1);
    mouse(&mut app, &buffer, last, Down(Left));
    mouse(&mut app, &buffer, last, Up(Left));
    assert_eq!(app.middle.selected(), Some(first + capacity - 1));
    mouse(&mut app, &buffer, blank, Down(Left));
    mouse(&mut app, &buffer, blank, Up(Left));
    assert_eq!(app.middle.selected(), Some(first + capacity - 1));
    screen(&mut app, 60)?;
    assert_eq!(app.middle.offset(), first);
    Ok(())
}

#[test]
fn completing_cold_history_cancels_only_history_gestures() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for (pane, drag) in [(2, false), (2, true), (1, true)] {
        let path = temp.path().join(format!("pane-{pane}-drag-{drag}.git"));
        seed_snippets(&path, 1)?;
        let mut app = open(&path)?;
        app.start_history();
        assert_eq!(app.history_placeholder(), "Loading history…");
        let buffer = screen(&mut app, 60)?;
        let panel = app.lists[pane];
        let start = Position::new(panel.x + 1, panel.y + 1);
        let end = Position::new(start.x + u16::from(drag), start.y);
        mouse(&mut app, &buffer, start, Down(Left));
        if drag {
            assert!(mouse(&mut app, &buffer, end, Drag(Left)));
        }
        // Join here rather than racing the poll loop; its completion handler is the same.
        app.finish_history();
        assert!(app.revision().is_some());
        let updated = screen(&mut app, 60)?;
        let released = mouse(&mut app, &updated, end, Up(Left));
        assert_eq!(released, pane == 1);
        assert_eq!(app.clipboard.as_deref(), (pane == 1).then_some("Ex"));
    }
    Ok(())
}
