mod controls;
mod fill;
mod paste;
mod project_recovery;
mod review;
mod snippet_recovery;

use super::{App, app::Pane, modal::Modal, view};
use anyhow::Result;
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use ratatui::{Terminal, backend::TestBackend};
use snepit::{Vault, model::Status};
use std::path::Path;
use zeroize::Zeroizing;

fn fixture_key() -> Zeroizing<String> {
    Zeroizing::new("test-only passphrase".into())
}

fn key(app: &mut App, code: K) {
    app.key(KeyEvent::new(code, M::NONE));
}

fn press(app: &mut App, chars: &str) {
    for c in chars.chars() {
        key(app, K::Char(c));
    }
}

fn save(app: &mut App) {
    app.key(KeyEvent::new(K::Char('s'), M::CONTROL));
    assert!(app.modal.is_none(), "{}", app.notice);
}

fn create_project(app: &mut App, title: &str) {
    app.key(KeyEvent::new(K::Char('p'), M::ALT));
    press(app, title);
    save(app);
}

fn create_snippet(app: &mut App, title: &str, body: &str) {
    press(app, "a");
    press(app, title);
    key(app, K::Tab);
    key(app, K::Tab);
    app.paste(body);
    save(app);
}

fn open(path: &Path) -> Result<App> {
    Ok(App::new(Vault::open(path, fixture_key())?))
}

#[test]
fn sync_settings_mask_token_and_allow_cancel_after_invalid_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, ",");
    app.paste("https://previous.example.com");
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL));
    app.paste("http://example.com");
    let Some(Modal::SyncSettings(form)) = &app.modal else { panic!("expected settings") };
    assert_eq!(form.fields[0].value(), "http://example.com");
    key(&mut app, K::Tab);
    app.paste("sensitive-example-token");
    let mut screen = Terminal::new(TestBackend::new(80, 24))?;
    screen.draw(|f| view::draw(f, &mut app))?;
    let text: String = screen.backend().buffer().content.iter().map(|c| c.symbol()).collect();
    assert!(text.contains("Bearer token") && text.contains("•••"));
    assert!(!text.contains("sensitive-example-token"));
    app.key(KeyEvent::new(K::Char('s'), M::CONTROL));
    assert!(app.notice.contains("HTTPS") && app.modal.is_some());
    key(&mut app, K::Esc);
    assert!(app.modal.is_none() && app.mirror.is_none());
    Ok(())
}

#[test]
fn merge_review_keys_require_explicit_apply() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("local.git");
    let source = temp.path().join("incoming.git");
    let mut app = App::new(Vault::init(&path, fixture_key())?);
    drop(git2::build::RepoBuilder::new().bare(true).branch("vault").clone(path.to_str().unwrap(), &source)?);
    let mut other = Vault::open(&source, fixture_key())?;
    other.update(|c| { c.scratch = "incoming scratch".into(); Ok(()) })?;
    app.vault.update(|c| { c.scratch = "local scratch".into(); Ok(()) })?;
    let review = |app: &mut App| {
        press(app, "I");
        app.paste(source.to_str().unwrap());
        key(app, K::Enter);
    };
    review(&mut app);
    press(&mut app, "id");
    assert!(app.modal.is_none(), "{}", app.notice);
    assert_eq!(app.data().scratch, "local scratch");
    review(&mut app);
    key(&mut app, K::Enter);
    assert!(app.modal.is_none(), "{}", app.notice);
    assert_eq!(app.data().scratch, "incoming scratch");
    Ok(())
}

#[test]
fn capture_title_can_be_kept_or_replaced() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    press(&mut app, "a");
    let Some(Modal::Editor(editor)) = &app.modal else { panic!("expected capture") };
    let title = editor.fields[0].value();
    assert!(title.ends_with(" Snep"));
    assert_eq!(title.len(), 20);
    key(&mut app, K::Tab);
    save(&mut app);
    assert_eq!(app.snippet().unwrap().title, title);
    press(&mut app, "a");
    app.paste("Custom title");
    save(&mut app);
    assert_eq!(app.snippet().unwrap().title, "Custom title");
    Ok(())
}

#[test]
fn template_copy_expands_but_internal_duplicate_keeps_source() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_snippet(&mut app, "Leaf", "copied text");
    let id = app.selected_snippet()?;
    let source = format!("{{% include \"{id}\" %}}");
    press(&mut app, "aWrapper");
    key(&mut app, K::Tab);
    app.key(KeyEvent::new(K::Char('t'), M::CONTROL));
    key(&mut app, K::Tab);
    app.paste(&source);
    save(&mut app);
    press(&mut app, "y");
    assert_eq!(app.clipboard.take().as_deref(), Some("copied text"));
    press(&mut app, "vy");
    assert_eq!(app.clipboard.take().as_deref(), Some("copied text"));
    app.copy_visible()?;
    assert_eq!(app.clipboard.take().as_deref(), Some("copied text"));
    key(&mut app, K::Esc);
    press(&mut app, "P");
    let duplicate = app.snippet().unwrap();
    assert_eq!(duplicate.body, source);
    assert!(duplicate.expand_on_copy);
    assert!(duplicate.tags.is_empty());
    Ok(())
}

#[test]
fn new_items_accept_typing_and_existing_items_open_in_normal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    for (add, reopen) in [("a", "e"), ("wa", "wGe")] {
        press(&mut app, add);
        press(&mut app, "idea"); // The initial `i` is text, not a command.
        key(&mut app, K::Esc);
        assert!(
            matches!(&app.modal, Some(Modal::Editor(e)) if !e.insert && e.fields[0].value() == "idea")
        );
        assert!(app.data().draft.is_none());
        save(&mut app);
        press(&mut app, reopen);
        assert!(
            matches!(&app.modal, Some(Modal::Editor(e)) if !e.insert && e.fields[0].value() == "idea")
        );
        key(&mut app, K::Esc);
        assert!(app.modal.is_none());
    }
    Ok(())
}

#[test]
fn move_picker_files_a_snippet_then_returns_it_to_unfiled() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_project(&mut app, "Tools");
    let project = *app.data().projects.keys().next().unwrap();
    create_snippet(&mut app, "Example", "body");
    let id = app.selected_snippet()?;
    for (keys, destination) in [("mj", Some(project)), ("m", None)] {
        press(&mut app, keys);
        key(&mut app, K::Enter);
        assert_eq!(app.data().snippets[&id].project, destination);
    }
    Ok(())
}

#[test]
fn bulk_move_search_cancel_and_undo_as_one_revision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_project(&mut app, "Tools");
    let dest = *app.data().projects.keys().next().unwrap();
    for title in ["One", "Two", "Three"] {
        create_snippet(&mut app, title, "body");
    }
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL));
    let keep = app.selected_snippet()?;
    press(&mut app, "bm"); // Keep the current row unmarked.
    key(&mut app, K::Esc);
    assert_eq!(app.marks.count(), 2);
    press(&mut app, "M/tls");
    key(&mut app, K::Enter);
    key(&mut app, K::Enter);
    assert_eq!(app.marks.count(), 0);
    for (&id, s) in &app.data().snippets {
        assert_eq!(s.project, (id != keep).then_some(dest));
        assert_eq!(s.body, "body");
    }
    press(&mut app, "u");
    assert!(app.data().snippets.values().all(|s| s.project.is_none()));
    Ok(())
}

#[test]
fn keyboard_workflow_from_project_to_restored_revision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut app = App::new(Vault::init(&path, fixture_key())?);
    press(&mut app, "wa");
    app.paste("Parent");
    save(&mut app);
    press(&mut app, "wG");
    key(&mut app, K::Enter);
    press(&mut app, "waChild");
    save(&mut app);
    press(&mut app, "wG");
    key(&mut app, K::Enter);
    assert_eq!(
        app.data().project_path(app.filter.project.unwrap()),
        "Parent / Child"
    );

    press(&mut app, "[");
    create_snippet(&mut app, "Git tips", "git log\ngit status");
    let id = app.snippet_id().unwrap();
    assert!(app.data().snippets[&id].tags.contains("home"));
    press(&mut app, "sj");
    key(&mut app, K::Enter);
    assert_eq!(app.data().snippets[&id].status, Status::Ready);
    press(&mut app, "u");
    assert_eq!(app.data().snippets[&id].status, Status::Draft);
    app.key(KeyEvent::new(K::Char('r'), M::CONTROL));
    assert_eq!(app.data().snippets[&id].status, Status::Ready);

    press(&mut app, "e");
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    press(&mut app, "di");
    app.paste("git diff");
    save(&mut app);
    press(&mut app, "H");
    app.finish_history();
    press(&mut app, "Gx");
    assert!(matches!(&app.modal, Some(Modal::Preview(p)) if p.body.contains("+git diff")));
    key(&mut app, K::Esc);
    press(&mut app, "Ry");
    assert!(app.modal.is_none(), "{}", app.notice);
    assert_eq!(app.data().snippets[&id].body, "git log\ngit status");
    assert_eq!(app.vault.history(id)?[0].action, "Restored version");

    let project = app.data().snippets[&id].project;
    press(&mut app, "rn");
    assert!(!app.data().snippets[&id].archived);
    press(&mut app, "ryC");
    assert!(app.data().snippets[&id].archived);
    assert_eq!(app.snippet_id(), Some(id));
    assert_eq!(app.data().snippets[&id].project, project);
    press(&mut app, "ryC");
    press(&mut app, "Dn");
    assert!(app.data().snippets.contains_key(&id));
    drop(app);
    let mut app = open(&path)?;
    assert_eq!(app.data().snippets[&id].body, "git log\ngit status");
    press(&mut app, "m");
    key(&mut app, K::Enter);
    assert!(app.data().snippets[&id].project.is_none());
    press(&mut app, "Dy");
    assert!(!app.data().snippets.contains_key(&id));
    assert_eq!(app.vault.history(id)?[0].action, "Deleted");
    Ok(())
}

#[test]
fn parked_draft_scratch_and_context_survive_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("vault.git");
    let mut app = App::new(Vault::init(&path, fixture_key())?);
    press(&mut app, "cai");
    app.paste("Personal");
    key(&mut app, K::Tab);
    app.paste("personal, cli");
    save(&mut app);
    press(&mut app, "cG");
    key(&mut app, K::Enter);
    press(&mut app, "aJournal");
    key(&mut app, K::Esc);
    key(&mut app, K::Esc);
    assert!(app.data().draft.is_some());
    assert!(app.data().snippets.is_empty());

    press(&mut app, "\\");
    app.paste("first line\r\n\r\tsecond line \r");
    key(&mut app, K::Esc);
    key(&mut app, K::Esc);
    assert!(app.scratch_open);
    key(&mut app, K::Esc);
    assert!(!app.scratch_open);
    drop(app);

    let mut app = open(&path)?;
    assert_eq!(app.data().scratch, "first line\n\n\tsecond line \n");
    press(&mut app, "U");
    assert!(matches!(&app.modal, Some(Modal::Editor(editor)) if !editor.insert));
    key(&mut app, K::Tab);
    key(&mut app, K::Tab);
    press(&mut app, "i");
    app.paste("A journal command");
    save(&mut app);
    assert_eq!(app.snippet().unwrap().body, "A journal command");
    assert!(app.data().draft.is_none());
    press(&mut app, "cG");
    key(&mut app, K::Enter);
    press(&mut app, "/Jrn");
    key(&mut app, K::Enter);
    assert_eq!(app.snippets.len(), 1);
    press(&mut app, "fmissing");
    key(&mut app, K::Enter);
    assert!(app.snippets.is_empty());
    key(&mut app, K::Esc);
    assert_eq!(app.snippets.len(), 1);
    Ok(())
}

#[test]
fn sidebar_add_uses_the_highlighted_project_not_the_active_filter() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_project(&mut app, "Alpha");
    create_project(&mut app, "Beta");
    press(&mut app, "hG");
    key(&mut app, K::Enter); // Activate Beta and return to the snippet pane.
    let active = app.filter.project.unwrap();
    press(&mut app, "hka"); // Highlight Alpha without activating it.
    app.paste("Child");
    save(&mut app);
    assert_eq!(app.filter.project, Some(active));
    assert!(app.data().snippets.is_empty());
    assert!(
        app.data()
            .projects
            .keys()
            .any(|&id| app.data().project_path(id) == "Alpha / Child")
    );

    press(&mut app, "l");
    create_snippet(&mut app, "Snippet in Beta", "body");
    assert_eq!(app.snippet().unwrap().project, Some(active));
    Ok(())
}

#[test]
fn switching_from_archived_project_clears_creation_scope() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_project(&mut app, "Old project");
    let id = *app.data().projects.keys().next().unwrap();
    press(&mut app, "hGryCwG");
    key(&mut app, K::Enter);
    assert!(app.filter.archived && app.data().projects[&id].archived);
    assert_eq!(app.filter.project, Some(id));
    press(&mut app, "C");
    assert!(!app.filter.archived);
    assert_eq!(app.filter.project, None);
    create_snippet(&mut app, "New snippet", "body");
    assert_eq!(app.snippet().unwrap().project, None);
    create_project(&mut app, "New project");
    assert!(app.data().projects.values().all(|p| p.parent.is_none()));
    Ok(())
}

#[test]
fn project_parent_path_survives_parking_and_moves_the_whole_subtree() -> Result<()> {
    use snepit::model::{Project, Snippet};
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("vault.git");
    let mut vault = Vault::init(&repo, fixture_key())?;
    let (root, leaf, snippet) = vault.update(|c| {
        let root = c.add_project(Project { title: "Source".into(), ..Default::default() });
        let leaf = c.add_project(Project { title: "Leaf".into(), parent: Some(root), ..Default::default() });
        let snippet = c.add_snippet(Snippet { title: "Keep me".into(), project: Some(leaf), ..Default::default() });
        let dest = c.add_project(Project { title: "Destination".into(), ..Default::default() });
        c.add_project(Project { title: "Nested".into(), parent: Some(dest), ..Default::default() });
        Ok((root, leaf, snippet))
    })?;
    let mut app = App::new(vault);
    app.edit_project(root, false)?;
    press(&mut app, "diMoved");
    key(&mut app, K::Tab);
    app.paste("Source / Leaf");
    app.key(KeyEvent::new(K::Char('s'), M::CONTROL));
    assert!(app.notice.contains("cycle"));
    assert_eq!(app.data().project_path(root), "Source");
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL));
    app.paste("Destination/Nested");
    key(&mut app, K::Esc);
    key(&mut app, K::Esc);
    assert_eq!(app.data().project_path(root), "Source");
    drop(app);
    let mut app = open(&repo)?;
    app.resume_draft()?;
    save(&mut app);
    assert_eq!(app.data().project_path(leaf), "Destination / Nested / Moved / Leaf");
    assert_eq!(app.data().snippets[&snippet].project, Some(leaf));
    app.edit_project(root, false)?;
    key(&mut app, K::Tab);
    press(&mut app, "d");
    save(&mut app);
    assert_eq!(app.data().project_path(leaf), "Moved / Leaf");
    Ok(())
}

#[test]
fn project_archive_confirmation_returns_to_unsaved_editor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_project(&mut app, "Tools");
    let id = *app.data().projects.keys().next().unwrap();
    app.edit_project(id, true)?;
    press(&mut app, "i");
    app.paste("unsaved notes");
    key(&mut app, K::Esc);
    press(&mut app, "rr");
    assert!(matches!(&app.modal, Some(Modal::Confirm(question, _)) if question.contains("Tools")));
    key(&mut app, K::Esc);
    assert!(matches!(&app.modal, Some(Modal::Editor(_))));
    assert!(!app.data().projects[&id].archived);
    press(&mut app, "ry");
    assert!(app.data().projects[&id].archived);
    save(&mut app);
    assert_eq!(app.data().projects[&id].notes, "unsaved notes");
    Ok(())
}

#[test]
fn archived_draft_destination_is_rejected_at_save() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    create_project(&mut app, "Old project");
    press(&mut app, "wG");
    key(&mut app, K::Enter);
    let id = app.filter.project.unwrap();
    press(&mut app, "aParked snippet");
    key(&mut app, K::Esc);
    key(&mut app, K::Esc);
    app.request_archive(super::modal::Target::Project(id))?;
    press(&mut app, "yU");
    app.key(KeyEvent::new(K::Char('s'), M::CONTROL));
    assert!(app.notice.contains("destination is archived"));
    assert!(app.modal.is_some() && app.data().draft.is_some());
    assert!(app.data().snippets.is_empty());
    app.key(KeyEvent::new(K::Char('x'), M::CONTROL));
    assert!(app.modal.is_some());
    app.key(KeyEvent::new(K::Char('x'), M::CONTROL));
    assert!(app.modal.is_none() && app.data().draft.is_some());
    Ok(())
}

#[test]
fn three_pane_rendering_and_sanitized_preview() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = App::new(Vault::init(&temp.path().join("vault.git"), fixture_key())?);
    // Stored content (e.g. from the core API) still needs a safe display projection.
    app.vault.update(|data| {
        data.add_snippet(snepit::model::Snippet {
            title: "Example".into(),
            body: "\n  \none\n\n  three\x1b[31m\nfour".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    app.sync();
    press(&mut app, "H");
    assert!(app.focus == Pane::Right);
    app.finish_history();
    let mut terminal = Terminal::new(TestBackend::new(100, 28))?;
    let frame = terminal.draw(|f| view::draw(f, &mut app))?;
    let cells: String = frame
        .buffer
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    for label in [
        "Contexts / Projects",
        "w projects",
        "Snippets",
        "Properties",
        "History",
        "Captured",
    ] {
        assert!(cells.contains(label), "Rendered layout lacks {label}");
    }
    assert!(cells.contains("i to copy"));
    let id = app.selected_snippet()?.to_string();
    press(&mut app, "i");
    assert_eq!(app.clipboard.as_deref(), Some(id.as_str()));
    let pane = app.lists[1];
    for (row, expected) in ["Example", "  one", "", "    three[31m", ""]
        .into_iter()
        .enumerate()
    {
        let rendered: String = (pane.x + 1..pane.right() - 1)
            .map(|x| frame.buffer[(x, pane.y + 1 + row as u16)].symbol())
            .collect();
        assert_eq!(rendered.trim_end(), expected);
    }
    key(&mut app, K::Enter);
    let frame = terminal.draw(|f| view::draw(f, &mut app))?;
    let cells: String = frame
        .buffer
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(cells.contains("three[31m"));
    assert!(cells.contains("four"));
    assert!(!cells.contains('\x1b'));
    Ok(())
}
