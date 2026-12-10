use super::*;
use crate::rows::COPY_ICON;
use egui::{Context, Event, FullOutput, Modifiers, PointerButton, RawInput, Rect};

fn frame(ctx: &Context, app: &mut Workspace, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960., 640.),
            )),
            events,
            ..Default::default()
        },
        |ctx| app.show(ctx),
    )
}

fn click(ctx: &Context, app: &mut Workspace, label: &str, button: PointerButton) {
    click_nth(ctx, app, label, 0, button);
}

fn click_nth(
    ctx: &Context,
    app: &mut Workspace,
    label: &str,
    n: usize,
    button: PointerButton,
) -> FullOutput {
    click_frames(label, n, button, |events| frame(ctx, app, events))
}

fn edit_command(ctx: &Context, app: &mut Workspace, command: &str) {
    let mut menu = crate::menu::Menu::default();
    for label in ["Edit", command] {
        click_frames(label, 0, PointerButton::Primary, |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 640.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    menu.show(ctx, Some(app));
                    app.show(ctx);
                },
            )
        });
    }
}

fn click_frames(
    label: &str,
    n: usize,
    button: PointerButton,
    mut render: impl FnMut(Vec<Event>) -> FullOutput,
) -> FullOutput {
    let pos = text_center(&render(vec![]), label, n);
    render(vec![Event::PointerMoved(pos), pointer(pos, button, true)]);
    render(vec![pointer(pos, button, false)])
}

fn pointer(pos: egui::Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn key_press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        modifiers: Modifiers::NONE,
        pressed: true,
        repeat: false,
    }
}

fn tab_to(ctx: &Context, app: &mut Workspace, label: &str) {
    let pos = text_center(&frame(ctx, app, vec![]), label, 0);
    let layer = ctx.layer_id_at(pos).unwrap();
    for _ in 0..64 {
        frame(ctx, app, vec![key_press(Key::Tab)]);
        if ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| r.layer_id == layer && r.rect.contains(pos))
        {
            return;
        }
    }
    panic!("could not Tab to {label}");
}

fn text_center(frame: &FullOutput, label: &str, n: usize) -> egui::Pos2 {
    frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.pos + t.galley.size() / 2.)
            }
            _ => None,
        })
        .nth(n)
        .unwrap_or_else(|| panic!("missing {label} #{n}"))
}

fn vault_fixture() -> Result<(tempfile::TempDir, Vault)> {
    let temp = tempfile::tempdir()?;
    let vault = Vault::init(
        &temp.path().join("vault.git"),
        String::from("project fixture passphrase").into(),
    )?;
    Ok((temp, vault))
}

#[test]
fn switching_large_projects_keeps_keyboard_jumps_visible() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let mut projects = Vec::new();
    vault.update(|c| {
        for name in ["Left", "Right"] {
            let project = c.add_project(Project {
                title: name.into(),
                ..Default::default()
            });
            projects.push(project);
            for n in 0..300 {
                c.add_snippet(Snippet {
                    title: format!("{name} {n:03}.toml"),
                    body: format!("field = {n} # preview\n").repeat(1 + n % 5),
                    project: Some(project),
                    ..Default::default()
                });
            }
        }
        Ok(())
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    frame(&ctx, &mut app, vec![]);
    let started = std::time::Instant::now();
    for &project in projects.iter().cycle().take(8) {
        app.filter.project = Some(project);
        frame(&ctx, &mut app, vec![]);
    }
    eprintln!("8 project switch frames: {:?}", started.elapsed());
    // The last snippet is well outside the starting viewport. Check the middle pane,
    // not the duplicated title in Properties, to ensure the list actually scrolled.
    let _ = ctx.run(
        RawInput {
            modifiers: Modifiers::SHIFT,
            events: vec![Event::Key {
                key: Key::G,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::SHIFT,
            }],
            ..Default::default()
        },
        |ctx| app.show(ctx),
    );
    frame(&ctx, &mut app, vec![]);
    let out = frame(&ctx, &mut app, vec![]);
    assert_eq!(
        app.vault.collection().snippets[&app.selected.unwrap()].title,
        "Right 299.toml"
    );
    let tail = "field = 299 # preview\n".repeat(5);
    let painted = |out: &FullOutput, text: &str| {
        out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == text && s.clip_rect.intersects(Rect::from_min_size(t.pos, t.galley.size()))))
    };
    assert!(painted(&out, tail.trim_end()));
    click(&ctx, &mut app, "Left", PointerButton::Primary);
    assert!(painted(
        &frame(&ctx, &mut app, vec![]),
        "field = 0 # preview"
    ));
    Ok(())
}

#[test]
fn scrolling_snippet_content_keeps_notes_and_list_in_place() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    vault.update(|c| {
        for n in 0..40 {
            c.add_snippet(Snippet {
                title: format!("Row {n:02}"), body: "long line\n".repeat(200),
                notes: "note\n".repeat(100), ..Default::default()
            });
        }
        Ok(())
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    let visible_row = |out: FullOutput| out.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.job.text.starts_with("Row ") && t.pos.x < 600.0 && s.clip_rect.contains(t.pos) =>
            Some((t.galley.job.text.clone(), t.pos)),
        _ => None,
    }).unwrap();
    let scroll = |pos| vec![Event::PointerMoved(pos), Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -7.0), modifiers: Modifiers::NONE,
    }];
    let first = visible_row(frame(&ctx, &mut app, vec![]));
    for _ in 0..40 { frame(&ctx, &mut app, scroll(first.1)); }
    let before = visible_row(frame(&ctx, &mut app, vec![]));
    assert_ne!(first.0, before.0);

    let id = app.selected.unwrap();
    app.edit(Draft::Snippet(Some(id), app.vault.collection().snippets[&id].clone()));
    frame(&ctx, &mut app, vec![]);
    let field = |name| ctx.read_response(egui::Id::new(name)).unwrap();
    let notes = field("Notes").interact_rect;
    assert!(notes.height() > 20.0 && notes.bottom() <= 640.0);
    let content = field("Content");
    assert!(content.interact_rect.bottom() <= notes.top());
    for _ in 0..8 { frame(&ctx, &mut app, scroll(content.interact_rect.center())); }
    assert!(field("Content").rect.top() < content.rect.top());
    assert_eq!(field("Notes").interact_rect, notes);

    app.finish(Action::Park)?;
    assert_eq!(visible_row(frame(&ctx, &mut app, vec![])), before);
    Ok(())
}

#[test]
fn bulk_delete_targets_only_visible_marks_after_filtering() -> Result<()> {
    use PointerButton::Primary;
    let (_temp, mut vault) = vault_fixture()?;
    vault.update(|c| {
        for title in ["Batch 1", "Keep", "Batch 2"] {
            c.add_snippet(Snippet {
                title: title.into(),
                ..Default::default()
            });
        }
        Ok(())
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    edit_command(&ctx, &mut app, "Toggle mark");
    assert_eq!(app.marks.count(), 1);
    edit_command(&ctx, &mut app, "Clear marks");
    assert_eq!(app.marks.count(), 0);
    edit_command(&ctx, &mut app, "Mark all matches");
    assert_eq!(app.marks.count(), 3);
    app.filter.title = "Batch".into();
    edit_command(&ctx, &mut app, "Delete marked (2)…");
    click(&ctx, &mut app, "Cancel [Esc]", Primary);
    assert_eq!(
        (app.vault.collection().snippets.len(), app.marks.count()),
        (3, 2)
    );
    edit_command(&ctx, &mut app, "Delete marked (2)…");
    click(&ctx, &mut app, "Delete marked [Y]", Primary);
    let titles: Vec<_> = app
        .vault
        .collection()
        .snippets
        .values()
        .map(|s| &s.title)
        .collect();
    assert_eq!(titles, ["Keep"]);
    assert_eq!(app.marks.count(), 0);
    Ok(())
}

#[test]
fn edit_menu_undo_and_redo_saved_vault_changes() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    assert!(!vault.can_undo());
    vault.update(|c| {
        c.add_snippet(Snippet {
            title: "Original".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    edit_command(&ctx, &mut app, "Undo vault change");
    assert!(app.vault.collection().snippets.is_empty());
    assert!(app.selected.is_none());
    assert!(!app.vault.can_undo());
    assert!(app.vault.can_redo());
    edit_command(&ctx, &mut app, "Redo vault change");
    assert_eq!(
        app.vault.collection().snippets[&app.selected.unwrap()].title,
        "Original"
    );
    assert!(!app.vault.can_redo());
    Ok(())
}

#[test]
fn bulk_shortcuts_use_windows_modifiers_and_respect_text_focus() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    vault.update(|c| {
        for title in ["A", "B"] {
            c.add_snippet(Snippet {
                title: title.into(),
                ..Default::default()
            });
        }
        Ok(())
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    frame(&ctx, &mut app, vec![]);
    let key = |app: &mut Workspace, key, modifiers| {
        let _ = ctx.run(
            RawInput {
                modifiers,
                events: vec![Event::Key {
                    key,
                    modifiers,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                }],
                ..Default::default()
            },
            |ctx| app.show(ctx),
        );
    };
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    key(&mut app, Key::B, Modifiers::NONE);
    assert_eq!(app.marks.count(), 1);
    key(&mut app, Key::A, ctrl);
    assert_eq!(app.marks.count(), 2);
    key(&mut app, Key::Escape, Modifiers::NONE);
    assert_eq!(app.marks.count(), 0);
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("title search")));
    key(&mut app, Key::A, ctrl);
    assert_eq!(app.marks.count(), 0);
    Ok(())
}

#[test]
fn deleted_snippet_can_be_recovered_by_keyboard_even_with_an_empty_list() -> Result<()> {
    let (temp, mut vault) = vault_fixture()?;
    let original = Snippet {
        title: "Only snippet".into(),
        body: "saved body".into(),
        notes: "saved notes".into(),
        ..Default::default()
    };
    let id = vault.update(|c| {
        let id = c.add_snippet(original.clone());
        Ok(id)
    })?;
    let saved = vault.collection().snippets[&id].clone();
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    let key = |app: &mut Workspace, key, modifiers| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960., 640.),
                )),
                modifiers,
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ctx| app.show(ctx),
        );
    };
    frame(&ctx, &mut app, vec![]);
    key(&mut app, Key::D, Modifiers::SHIFT);
    assert!(matches!(
        app.confirmation,
        Some(VaultAction::DeleteSnippet(_))
    ));
    frame(&ctx, &mut app, vec![]);
    key(&mut app, Key::N, Modifiers::NONE);
    assert_eq!(app.vault.collection().snippets[&id], saved);
    assert!(app.confirmation.is_none());
    click_nth(&ctx, &mut app, "Only snippet", 1, PointerButton::Secondary);
    click(
        &ctx,
        &mut app,
        "Delete snippet… [Shift+D]",
        PointerButton::Primary,
    );
    click(&ctx, &mut app, "Delete snippet [Y]", PointerButton::Primary);
    assert!(app.vault.collection().snippets.is_empty());
    drop(app);
    // A reopened vault has no live row to drive the properties pane's history worker.
    let vault = Vault::open(
        &temp.path().join("vault.git"),
        String::from("project fixture passphrase").into(),
    )?;
    let mut app = Workspace::new(vault);
    for confirm in [false, true] {
        frame(&ctx, &mut app, vec![]);
        key(&mut app, Key::R, Modifiers::SHIFT);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while matches!(app.recovery, Some(recovery::RecoveryPicker::Loading)) {
            assert!(
                std::time::Instant::now() < deadline,
                "history load timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&ctx, &mut app, vec![]);
        }
        assert!(
            matches!(app.recovery, Some(recovery::RecoveryPicker::Ready(_))),
            "{}",
            app.message
        );
        frame(&ctx, &mut app, vec![]);
        key(&mut app, Key::Enter, Modifiers::NONE);
        assert!(matches!(
            app.confirmation,
            Some(VaultAction::RecoverSnippet(_))
        ));
        assert!(app.vault.collection().snippets.is_empty());
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        key(
            &mut app,
            if confirm { Key::Y } else { Key::N },
            Modifiers::NONE,
        );
        assert_eq!(app.vault.collection().snippets.contains_key(&id), confirm);
    }
    let recovered = &app.vault.collection().snippets[&id];
    assert_eq!(
        *recovered,
        Snippet {
            modified: recovered.modified,
            ..saved
        }
    );
    assert_eq!(app.selected, Some(id));
    assert_eq!(app.vault.cached_deleted_snippets().unwrap().count(), 0);
    Ok(())
}

#[test]
fn snippet_move_search_targets_marks_or_clicked_row() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let dest = vault.update(|c| {
        let dest = c.add_project(Project {
            title: "Tools".into(),
            ..Default::default()
        });
        for title in ["One", "Two"] {
            c.add_snippet(Snippet {
                title: title.into(),
                ..Default::default()
            });
        }
        Ok(dest)
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    edit_command(&ctx, &mut app, "Mark all matches");
    edit_command(&ctx, &mut app, "Move marked (2)…");
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::Escape)]);
    assert!(app.snippet_move.is_none());
    assert_eq!(app.marks.count(), 2);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::M)]);
    frame(&ctx, &mut app, vec![]);
    frame(
        &ctx,
        &mut app,
        vec![Event::Text("no match".into()), key(Key::Enter)],
    );
    assert!(app.snippet_move.is_some());
    frame(&ctx, &mut app, vec![key(Key::Escape)]);
    edit_command(&ctx, &mut app, "Move marked (2)…");
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("tls".into())]);
    frame(&ctx, &mut app, vec![key(Key::Enter)]);
    assert_eq!(app.marks.count(), 0);
    assert!(
        app.vault
            .collection()
            .snippets
            .values()
            .all(|s| s.project == Some(dest))
    );
    click(&ctx, &mut app, "Two", Secondary);
    click(&ctx, &mut app, "Move snippet… [m]", Primary);
    click(&ctx, &mut app, "Unfiled (no project)", Primary);
    for s in app.vault.collection().snippets.values() {
        assert_eq!(s.project, (s.title == "One").then_some(dest));
    }
    Ok(())
}

#[test]
fn row_copy_uses_the_clicked_snippet_and_leaves_selection_alone() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let literal = "line one\r\n{% include \"99\" %}\r\n";
    let first = vault.update(|c| {
        let first = c.add_snippet(Snippet {
            title: "A".into(),
            body: literal.into(),
            ..Default::default()
        });
        for (title, body) in [
            ("B", format!("before {{% include \"{first}\" %}} after")),
            ("C", "{% include \"d85b1407-6266-4ef3-92ee-70a3d70c0999\" %}".into()),
        ] {
            c.add_snippet(Snippet {
                title: title.into(),
                body,
                expand_on_copy: true,
                ..Default::default()
            });
        }
        Ok(first)
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    let layout = frame(&ctx, &mut app, vec![]);
    for shape in layout.shapes {
        if let egui::Shape::Text(t) = shape.shape
            && t.galley.job.text == COPY_ICON
        {
            let gap = shape.clip_rect.right() - (t.pos.x + t.galley.size().x);
            assert!(
                (0.0..24.0).contains(&gap),
                "Copy icon not at right edge: {gap}"
            );
        }
    }
    for (n, expected) in [
        Some(literal.into()),
        Some(format!("before {literal} after")),
        None,
    ]
    .into_iter()
    .enumerate()
    {
        let out = click_nth(&ctx, &mut app, COPY_ICON, n, PointerButton::Primary);
        let copied: Vec<_> = out
            .platform_output
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                egui::OutputCommand::CopyText(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(copied, expected.iter().collect::<Vec<_>>());
        assert_eq!(app.selected, Some(first));
    }
    assert!(app.message.contains("99"));
    Ok(())
}

fn copied(out: &FullOutput) -> Option<&str> {
    out.platform_output
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            egui::OutputCommand::CopyText(s) => Some(s.as_str()),
            _ => None,
        })
}

#[test]
fn language_completion_filters_and_accepts_the_first_match() -> Result<()> {
    let (_temp, vault) = vault_fixture()?;
    let mut app = Workspace::new(vault);
    app.create(false, None);
    let ctx = Context::default();
    click(&ctx, &mut app, "Auto", PointerButton::Primary);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("PoWeR".into())]);
    let list = frame(&ctx, &mut app, vec![]);
    let visible = |label: &str| {
        list.shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == label))
    };
    assert!(visible("PowerShell") && !visible("Python"));
    frame(
        &ctx,
        &mut app,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    let Draft::Snippet(_, item) = app.editor.as_ref().unwrap().updated() else {
        panic!()
    };
    assert_eq!(item.language.as_deref(), Some("PowerShell"));
    Ok(())
}

fn begin_fill(ctx: &Context, app: &mut Workspace, body: &str, via_menu: bool) {
    if via_menu {
        click(ctx, app, body, PointerButton::Secondary);
        click(ctx, app, "Copy content [y]", PointerButton::Primary);
    } else {
        frame(ctx, app, vec![]);
        let out = frame(
            ctx,
            app,
            vec![Event::Key {
                key: Key::Y,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(copied(&out), None);
    }
}

#[test]
fn restore_focus_waits_for_editor_then_targets_title_search() -> Result<()> {
    let (_temp, vault) = vault_fixture()?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    app.create(false, None);
    app.request_title_search();
    frame(&ctx, &mut app, vec![]);
    assert!(app.editor.is_some() && app.focus_title);
    app.finish(Action::Park)?;
    frame(&ctx, &mut app, vec![]);
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("title search"))));
    frame(&ctx, &mut app, vec![Event::Text("needle".into())]);
    assert_eq!(app.filter.title, "needle");
    assert!(!app.focus_title);
    Ok(())
}

#[test]
fn fill_previews_then_saves_and_copies_only_on_confirmation() -> Result<()> {
    use PointerButton::Primary;
    let (_temp, mut vault) = vault_fixture()?;
    let body = r#"{% let who = input("Name", true) %}{{ who }} / {{ who }}"#;
    let source = vault.update(|c| {
        let source = c.add_snippet(Snippet {
            title: "Greeting".into(),
            body: body.into(),
            expand_on_copy: true,
            ..Default::default()
        });
        Ok(source)
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for confirm in [false, true] {
        begin_fill(&ctx, &mut app, body, confirm);
        frame(&ctx, &mut app, vec![]);
        click(&ctx, &mut app, "Next [Enter]", Primary); // required: stays on Name
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("A&B".into())]);
        let out = frame(&ctx, &mut app, vec![key(Key::Enter, true)]);
        assert_eq!(copied(&out), None);
        // Repeated Enter from the input page must not confirm the preview.
        let held = frame(&ctx, &mut app, vec![key(Key::Enter, true)]);
        assert_eq!(copied(&held), None);
        let preview = frame(&ctx, &mut app, vec![key(Key::Enter, false)]);
        assert!(
            preview.shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == "A&B / A&B")
            )
        );
        assert_eq!(app.vault.collection().snippets.len(), 1);
        let out = frame(
            &ctx,
            &mut app,
            vec![key(if confirm { Key::Enter } else { Key::Escape }, true)],
        );
        assert_eq!(copied(&out), confirm.then_some("A&B / A&B"));
        assert!(app.fill.is_none());
    }
    let items = &app.vault.collection().snippets;
    assert_eq!(items.len(), 2);
    assert_eq!(items[&source].body, body);
    let result = &items[&app.selected.unwrap()];
    let stamp = result.title.strip_prefix("Greeting — ").unwrap();
    assert_eq!(stamp.len(), 15);
    assert_eq!(&stamp[8..9], "T");
    assert!(!result.expand_on_copy);
    assert_eq!(result.body, "A&B / A&B");
    Ok(())
}

#[cfg(windows)]
#[test]
fn shift_t_resolves_inputs_without_touching_the_clipboard() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    vault.update(|c| {
        c.add_snippet(Snippet {
            title: "Greeting".into(),
            expand_on_copy: true,
            body: r#"{% let name = input("Name", true, "Sam") %}Hello{{ tab() }} {{ name }}!{{ enter() }}"#.into(),
            ..Default::default()
        });
        Ok(())
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    frame(&ctx, &mut app, vec![]);
    let shift_t = Event::Key {
        key: Key::T,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    let out = ctx.run(
        RawInput {
            events: vec![shift_t],
            modifiers: Modifiers::SHIFT,
            ..Default::default()
        },
        |ctx| app.show(ctx),
    );
    assert_eq!(copied(&out), None);
    assert!(app.fill.is_some() && app.type_request.is_none());
    click(&ctx, &mut app, "Next [Enter]", PointerButton::Primary);
    let out = click_nth(
        &ctx,
        &mut app,
        "Save & continue to typing [Enter]",
        0,
        PointerButton::Primary,
    );
    assert_eq!(copied(&out), None);
    assert_eq!(app.type_request.as_deref(), Some("Hello\t Sam!\r\n"));
    assert_eq!(
        app.vault.collection().snippets[&app.selected.unwrap()].body,
        "Hello Sam!"
    );
    assert_eq!(app.vault.collection().snippets.len(), 2);
    Ok(())
}

#[test]
fn failed_fill_save_keeps_preview_and_does_not_copy() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let (project, source) = vault.update(|c| {
        let project = c.add_project(Project {
            title: "Work".into(),
            ..Default::default()
        });
        let source = c.add_snippet(Snippet {
            title: "Clock".into(),
            body: "{{ now }}".into(),
            expand_on_copy: true,
            project: Some(project),
            ..Default::default()
        });
        Ok((project, source))
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    app.resolve(&ctx, source, Output::ReviewAndCopy);
    app.vault.update(|c| {
        c.projects.get_mut(&project).unwrap().archived = true;
        Ok(())
    })?;
    let out = click_nth(
        &ctx,
        &mut app,
        "Save & copy [Enter]",
        0,
        PointerButton::Primary,
    );
    assert!(app.message.starts_with("Not saved:"));
    assert_eq!(copied(&out), None);
    assert_eq!(app.vault.collection().snippets.len(), 1);
    assert!(app.fill.is_some());
    Ok(())
}

#[test]
fn context_actions_use_the_clicked_snippet_and_revision() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let target = vault.update(|c| {
        c.add_snippet(Snippet {
            title: "First".into(),
            ..Default::default()
        });
        let target = c.add_snippet(Snippet {
            title: "Second".into(),
            body: "earlier".into(),
            ..Default::default()
        });
        Ok(target)
    })?;
    for body in ["middle", "current"] {
        vault.update(|c| {
            c.snippets.get_mut(&target).unwrap().body = body.into();
            Ok(())
        })?;
    }
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    click(&ctx, &mut app, "Second", Secondary);
    let out = click_nth(&ctx, &mut app, "Copy content [y]", 0, Primary);
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(s) if s == "current"))
    );
    assert_ne!(app.selected, Some(target));
    click(&ctx, &mut app, "Second", Secondary);
    click(&ctx, &mut app, "Archive [r]", Primary);
    assert!(!app.vault.collection().snippets[&target].archived);
    click(&ctx, &mut app, "Cancel [Esc]", Primary);
    assert!(!app.vault.collection().snippets[&target].archived);
    click(&ctx, &mut app, "Second", Secondary);
    click(&ctx, &mut app, "Archive [r]", Primary);
    click(&ctx, &mut app, "Archive snippet [Y]", Primary);
    assert!(app.vault.collection().snippets[&target].archived);
    app.filter.archived = true;
    let history = app.vault.history(target)?;
    let middle = history
        .iter()
        .filter(|r| r.action == "Updated")
        .nth(1)
        .unwrap();
    let pos = text_center(&frame(&ctx, &mut app, vec![]), "Find revision (/)", 0);
    // Input can be batched: the field both gains and loses focus this frame.
    let filtered = frame(
        &ctx,
        &mut app,
        vec![
            Event::PointerMoved(pos),
            pointer(pos, Primary, true),
            pointer(pos, Primary, false),
            key_press(Key::U),
            Event::Text("updated".into()),
            key_press(Key::Enter),
        ],
    );
    assert!(!app.history.modal_open());
    assert!(
        app.vault.collection().snippets[&target].archived,
        "typing u must not undo the archive"
    );
    let latest = snepit::revision_labels::version_label(&history[0]);
    assert!(
        !filtered
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == latest))
    );
    let label = snepit::revision_labels::version_label(middle);
    for simultaneous in [true, false] {
        if simultaneous {
            let pos = text_center(&frame(&ctx, &mut app, vec![]), &label, 0);
            frame(
                &ctx,
                &mut app,
                vec![
                    Event::PointerMoved(pos),
                    pointer(pos, Secondary, true),
                    pointer(pos, Secondary, false),
                    key_press(Key::X),
                ],
            );
        } else {
            click(&ctx, &mut app, &label, Secondary);
            tab_to(&ctx, &mut app, "Preview [Enter/v]");
            frame(&ctx, &mut app, vec![key_press(Key::X)]);
        }
        let compared = frame(&ctx, &mut app, vec![]);
        assert!(compared.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text.contains("-middle") && t.galley.job.text.contains("+current"))), "simultaneous click and shortcut: {simultaneous}");
        click(&ctx, &mut app, "Close [Esc]", Primary);
    }
    click(&ctx, &mut app, &label, Secondary);
    click(&ctx, &mut app, "Restore [Shift+R]", Primary);
    assert_eq!(app.vault.collection().snippets[&target].body, "current");
    click(&ctx, &mut app, "Restore content [Y]", Primary);
    assert_eq!(app.vault.collection().snippets[&target].body, "middle");
    Ok(())
}

#[test]
fn sidebar_menu_leaves_typing_to_focused_revision_search() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let id = vault.update(|c| {
        let id = c.add_snippet(Snippet {
            title: "First".into(),
            ..Default::default()
        });
        Ok(id)
    })?;
    vault.history(id)?; // Warm the history index before exercising keyboard focus.
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    click(&ctx, &mut app, "All contexts", PointerButton::Secondary);
    tab_to(&ctx, &mut app, "Find revision (/)");
    assert!(ctx.is_context_menu_open());
    let typed = frame(
        &ctx,
        &mut app,
        vec![key_press(Key::A), Event::Text("a".into())],
    );
    assert!(app.context_editor.is_none());
    assert!(
        typed
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == "a"))
    );
    Ok(())
}

#[test]
fn archive_shortcut_confirms_both_directions_and_preserves_project() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let (id, project) = vault.update(|c| {
        let root = c.add_project(Project {
            title: "Tools".into(),
            ..Default::default()
        });
        let project = c.add_project(Project {
            title: "Build".into(),
            parent: Some(root),
            ..Default::default()
        });
        let id = c.add_snippet(Snippet {
            title: "Example".into(),
            project: Some(project),
            ..Default::default()
        });
        Ok((id, project))
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    let key = |app: &mut Workspace, key| {
        frame(
            &ctx,
            app,
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
    };
    click(&ctx, &mut app, "Tools / Build", PointerButton::Primary);
    for archived in [false, true] {
        if archived {
            click(&ctx, &mut app, "Archived", PointerButton::Primary);
            assert_eq!(app.filter.project, Some(project));
            click(&ctx, &mut app, "Tools", PointerButton::Primary);
            assert_eq!(app.selected, Some(id));
            click(&ctx, &mut app, "Tools / Build", PointerButton::Primary);
            assert_eq!(app.filter.project, Some(project));
        }
        key(&mut app, Key::L); // Archive the snippet, not the highlighted project.
        let before = app.vault.history(id)?.len();
        key(&mut app, Key::R);
        key(&mut app, Key::R);
        key(&mut app, Key::Escape);
        assert!(app.confirmation.is_none());
        assert_eq!(app.vault.history(id)?.len(), before);
        key(&mut app, Key::R);
        key(&mut app, Key::Y);
        let item = &app.vault.collection().snippets[&id];
        assert_eq!(item.archived, !archived);
        assert_eq!(item.project, Some(project));
        assert_eq!(
            app.vault.collection().project_path(project),
            "Tools / Build"
        );
    }
    assert_eq!(
        app.filter.project, None,
        "the last archived snippet was restored"
    );
    Ok(())
}

#[test]
fn context_menu_edits_the_clicked_filter_and_validates_new_contexts() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, vault) = vault_fixture()?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    let type_in = |app: &mut Workspace, field: &str, text: &str| {
        frame(&ctx, app, vec![]);
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(field)));
        frame(&ctx, app, vec![Event::Text(text.into())]);
    };
    click(&ctx, &mut app, "Home", Primary);
    click(&ctx, &mut app, "Work", Secondary);
    click(&ctx, &mut app, "Edit context [e]", Primary);
    type_in(&mut app, "Context name", " Team");
    click(&ctx, &mut app, "Save (Ctrl+S)", Primary);
    assert_eq!(app.filter.context, Some(0));
    assert_eq!(app.vault.collection().contexts[1].name, "Work Team");

    click(&ctx, &mut app, "All contexts", Secondary);
    click(&ctx, &mut app, "New context [a]", Primary);
    type_in(&mut app, "Context name", "Lab");
    click(&ctx, &mut app, "Save (Ctrl+S)", Primary);
    assert!(app.context_editor.is_some()); // missing tags: keep the form for correction
    assert_eq!(app.vault.collection().contexts.len(), 2);
    type_in(
        &mut app,
        "Required tags (comma-separated)",
        "research, home, research",
    );
    click(&ctx, &mut app, "Save (Ctrl+S)", Primary);
    assert_eq!(
        app.vault.collection().contexts[2].tags,
        parse_tags("home, research")
    );
    assert_eq!(app.filter.context, Some(0));

    click(&ctx, &mut app, "Lab", Secondary);
    click(&ctx, &mut app, "Edit context [e]", Primary);
    type_in(&mut app, "Context name", " unwanted edit");
    click(&ctx, &mut app, "Cancel (Esc)", Primary);
    assert!(app.context_editor.is_none());
    assert_eq!(app.vault.collection().contexts[2].name, "Lab");
    Ok(())
}

#[test]
fn themed_border_tracks_the_active_pane_without_changing_headings() -> Result<()> {
    let (_temp, vault) = vault_fixture()?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    crate::theme::apply(&ctx, Some(snepit::appearance::Scheme::Plum));
    let check = |out: FullOutput, heading: &str| {
        let stroke = egui::Stroke::new(2.0_f32, ctx.style().visuals.hyperlink_color);
        let mut borders = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.stroke == stroke && r.rect.height() > 300.0 => Some(r.rect),
            _ => None,
        });
        let border = borders.next().expect("missing pane border");
        assert!(borders.next().is_none(), "more than one pane outlined");
        for title in ["Contexts", "Snippets (0)", "Properties"] {
            let center = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == title => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect("pane heading changed with focus");
            assert_eq!(border.contains(center), title == heading);
        }
    };
    for mode in [egui::Theme::Light, egui::Theme::Dark] {
        ctx.set_theme(mode);
        let out = click_nth(&ctx, &mut app, "All projects", 0, PointerButton::Primary);
        check(out, "Contexts");
        for heading in ["Snippets (0)", "Properties"] {
            let key = |pressed| Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            check(frame(&ctx, &mut app, vec![key(true)]), heading);
            frame(&ctx, &mut app, vec![key(false)]);
        }
    }
    Ok(())
}

#[test]
fn pane_navigation_keeps_the_cursor_separate_from_applied_filters() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let (project, first, last) = vault.update(|c| {
        let project = c.add_project(Project {
            title: "Tools".into(),
            ..Default::default()
        });
        let first = c.add_snippet(Snippet {
            title: "A".into(),
            ..Default::default()
        });
        let last = c.add_snippet(Snippet {
            title: "B".into(),
            project: Some(project),
            ..Default::default()
        });
        Ok((project, first, last))
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    frame(&ctx, &mut app, vec![]);
    let press = |app: &mut Workspace, key, modifiers| {
        let input = RawInput {
            modifiers,
            events: vec![Event::Key {
                key,
                modifiers,
                physical_key: None,
                pressed: true,
                repeat: false,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.show(ctx));
    };
    let key = |app: &mut Workspace, k| press(app, k, Modifiers::NONE);
    key(&mut app, Key::ArrowDown);
    assert_eq!(app.selected, Some(last));
    key(&mut app, Key::K);
    key(&mut app, Key::ArrowLeft);
    key(&mut app, Key::J);
    assert_eq!((app.pane, app.nav), (Pane::Sidebar, Nav::Context(Some(0))));
    assert_eq!((app.filter.context, app.selected), (None, Some(first)));
    key(&mut app, Key::Enter);
    assert_eq!(app.filter.context, Some(0));
    key(&mut app, Key::ArrowUp);
    key(&mut app, Key::Enter);
    press(&mut app, Key::G, Modifiers::SHIFT);
    assert_eq!(app.nav, Nav::Project(Some(project)));
    assert_eq!(app.filter.project, None);
    key(&mut app, Key::Y);
    key(&mut app, Key::R);
    assert!(
        matches!(app.confirmation, Some(VaultAction::Project(projects::Change::Archive(id, true))) if id == project)
    );
    key(&mut app, Key::Escape);
    key(&mut app, Key::A);
    assert!(
        matches!(app.editor.as_ref().unwrap().updated(), Draft::Project(None, p, _) if p.parent == Some(project))
    );
    app.finish(Action::Park)?;
    key(&mut app, Key::Enter);
    frame(&ctx, &mut app, vec![]);
    assert_eq!(
        (app.pane, app.filter.project, app.selected),
        (Pane::Snippets, Some(project), Some(last))
    );
    for (k, pane) in [
        (Key::Tab, Pane::History),
        (Key::Tab, Pane::Sidebar),
        (Key::ArrowRight, Pane::Snippets),
        (Key::H, Pane::Sidebar),
        (Key::L, Pane::Snippets),
    ] {
        key(&mut app, k);
        assert_eq!(app.pane, pane, "{k:?}");
        assert!(!ctx.wants_keyboard_input());
    }
    press(&mut app, Key::Tab, Modifiers::SHIFT);
    assert_eq!(app.pane, Pane::Sidebar);
    key(&mut app, Key::G);
    key(&mut app, Key::G);
    assert_eq!(app.nav, Nav::Context(None));
    key(&mut app, Key::Slash);
    frame(&ctx, &mut app, vec![Event::Text("jkhl".into())]);
    key(&mut app, Key::L);
    key(&mut app, Key::Tab);
    assert_eq!((&*app.projects, app.pane), ("jkhl", Pane::Sidebar));
    Ok(())
}

#[test]
fn project_delete_and_recovery_require_confirmation_and_preserve_the_subtree() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let (root, child, snippet) = vault.update(|c| {
        let root = c.add_project(Project {
            title: "Parent".into(),
            ..Default::default()
        });
        let child = c.add_project(Project {
            parent: Some(root),
            title: "Child".into(),
            ..Default::default()
        });
        let snippet = c.add_snippet(Snippet {
            project: Some(child),
            title: "Hidden".into(),
            archived: true,
            ..Default::default()
        });
        Ok((root, child, snippet))
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    click(&ctx, &mut app, "Parent / Child", Primary);
    for confirm in [false, true] {
        click(&ctx, &mut app, "Parent", Secondary);
        click(&ctx, &mut app, "Delete project… [Shift+D]", Primary);
        assert_eq!(app.filter.project, Some(child));
        assert_eq!(app.vault.deleted_projects().count(), 0);
        click(
            &ctx,
            &mut app,
            if confirm {
                "Delete project [Y]"
            } else {
                "Cancel [Esc]"
            },
            Primary,
        );
    }
    assert!(
        app.vault.collection().projects.is_empty() && app.vault.collection().snippets.is_empty()
    );
    assert_eq!(app.filter.project, None);
    app.filter.title = "no match".into();
    app.projects = "no match".into();
    for confirm in [false, true] {
        click(&ctx, &mut app, "All projects", Secondary);
        click(
            &ctx,
            &mut app,
            "Recover deleted project… [Shift+R]",
            Primary,
        );
        click(&ctx, &mut app, &format!("Parent (#{root})"), Primary);
        assert_eq!(
            app.vault.deleted_projects().collect::<Vec<_>>(),
            [(root, "Parent")]
        );
        click(
            &ctx,
            &mut app,
            if confirm {
                "Recover project [Y]"
            } else {
                "Cancel [Esc]"
            },
            Primary,
        );
    }
    assert_eq!(app.vault.collection().projects[&child].parent, Some(root));
    let item = &app.vault.collection().snippets[&snippet];
    assert!(item.archived && item.project == Some(child));
    assert_eq!(app.vault.deleted_projects().count(), 0);
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.selected, Some(snippet));
    assert_eq!(app.filter.project, Some(root));
    assert!(app.filter.archived && app.projects.is_empty());
    assert!(app.message.contains("0 active and 1 archived"));
    Ok(())
}

#[test]
fn recovering_a_project_opens_its_active_rows_even_from_an_unrelated_scope() -> Result<()> {
    let (temp, mut vault) = vault_fixture()?;
    let (project, other, live, archived, previously_deleted) = vault.update(|c| {
        let project = c.add_project(Project {
            title: "Restored".into(),
            ..Default::default()
        });
        let other = c.add_project(Project {
            title: "Unrelated".into(),
            ..Default::default()
        });
        let mut add = |name: &str, archived| {
            c.add_snippet(Snippet {
                title: name.into(),
                project: Some(project),
                archived,
                ..Default::default()
            })
        };
        let live = add("Active", false);
        let archived = add("Archived", true);
        let previously_deleted = add("Already deleted", false);
        Ok((project, other, live, archived, previously_deleted))
    })?;
    vault.delete_snippets(&[previously_deleted])?;
    vault.delete_project(project)?;
    let mut app = Workspace::new(vault);
    app.filter.project = Some(other);
    app.filter.archived = true;
    app.filter.content = "unrelated".into();
    projects::Change::Recover(project).apply(&mut app)?;
    frame(&Context::default(), &mut app, vec![]);
    assert_eq!(
        (app.filter.project, app.selected),
        (Some(project), Some(live))
    );
    assert!(!app.filter.archived);
    assert!(app.message.contains("1 active and 1 archived"));
    drop(app);
    let vault = Vault::open(
        &temp.path().join("vault.git"),
        String::from("project fixture passphrase").into(),
    )?;
    let saved = &vault.collection().snippets;
    assert_eq!(
        (saved[&live].project, saved[&archived].project),
        (Some(project), Some(project))
    );
    assert!(saved[&archived].archived && !saved.contains_key(&previously_deleted));
    Ok(())
}

#[test]
fn destructive_prompts_center_over_the_workspace_and_own_keyboard_input() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let project = vault.update(|c| {
        let project = c.add_project(Project {
            title: "Saved project".into(),
            ..Default::default()
        });
        c.draft = Some(Draft::Project(
            Some(project),
            Project {
                title: "Parked edit".into(),
                ..Default::default()
            },
            None,
        ));
        Ok(project)
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    let bounds = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960., 640.));
    let key = |app: &mut Workspace, key, modifiers| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(bounds),
                modifiers,
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ctx| app.show(ctx),
        );
    };
    let check_card = |app: &mut Workspace, heading, subject| {
        frame(&ctx, app, vec![]);
        let out = frame(&ctx, app, vec![]);
        let card = egui::AreaState::load(&ctx, "vault confirmation".into())
            .unwrap()
            .rect();
        assert!(bounds.contains_rect(card) && card.center().distance(bounds.center()) < 1.0);
        for text in [heading, subject, "All projects"] {
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == text)),
                "missing {text}"
            );
        }
    };
    click(&ctx, &mut app, "Saved project", PointerButton::Primary);
    for cancel in [Key::Escape, Key::N, Key::Enter] {
        key(&mut app, Key::D, Modifiers::SHIFT);
        assert!(app.confirmation.is_some(), "Shift+D before {cancel:?}");
        check_card(&mut app, "Delete project?", "Saved project");
        key(&mut app, Key::L, Modifiers::NONE);
        assert_eq!(app.pane, Pane::Sidebar);
        key(&mut app, cancel, Modifiers::NONE);
        assert!(
            app.confirmation.is_none() && app.vault.collection().projects.contains_key(&project)
        );
        frame(&ctx, &mut app, vec![]);
    }
    click(&ctx, &mut app, "Discard… [Shift+X]", PointerButton::Primary);
    check_card(&mut app, "Discard parked draft?", "Project: Parked edit");
    // Clicking the dimmed Resume button cancels, without opening the editor or discarding.
    click(&ctx, &mut app, "Resume", PointerButton::Primary);
    assert!(
        app.confirmation.is_none()
            && app.editor.is_none()
            && app.vault.collection().draft.is_some()
    );
    frame(&ctx, &mut app, vec![]);
    key(&mut app, Key::X, Modifiers::SHIFT);
    check_card(&mut app, "Discard parked draft?", "Project: Parked edit");
    key(&mut app, Key::Tab, Modifiers::NONE);
    key(&mut app, Key::Enter, Modifiers::NONE);
    assert!(app.confirmation.is_none() && app.vault.collection().draft.is_none());
    assert_eq!(
        app.vault.collection().projects[&project].title,
        "Saved project"
    );
    click(&ctx, &mut app, "Saved project", PointerButton::Primary);
    key(&mut app, Key::D, Modifiers::SHIFT);
    check_card(&mut app, "Delete project?", "Saved project");
    key(&mut app, Key::Y, Modifiers::NONE);
    assert!(app.confirmation.is_none() && app.vault.collection().projects.is_empty());
    Ok(())
}

#[test]
fn project_move_and_archive_keep_children_and_unsaved_editor_notes() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let (parent, target, child) = vault.update(|c| {
        let parent = c.add_project(Project {
            title: "Parent".into(),
            ..Default::default()
        });
        let target = c.add_project(Project {
            title: "Move me".into(),
            ..Default::default()
        });
        let child = c.add_project(Project {
            title: "Child".into(),
            parent: Some(target),
            ..Default::default()
        });
        Ok((parent, target, child))
    })?;
    let ctx = Context::default();
    let mut app = Workspace::new(vault);
    click(&ctx, &mut app, "Move me", Secondary);
    click(&ctx, &mut app, "Move project… [m]", Primary);
    let rows = frame(&ctx, &mut app, vec![]);
    assert!(!rows.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == "Move me" || t.galley.job.text == "Move me / Child")));
    click(&ctx, &mut app, "Parent", Primary);
    click(&ctx, &mut app, "Parent / Move me", Secondary);
    click(&ctx, &mut app, "Edit notes [n]", Primary);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("unsaved".into())]);
    click(&ctx, &mut app, "Archive / unarchive project…", Primary);
    frame(
        &ctx,
        &mut app,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(app.confirmation.is_none() && app.editor.is_some());
    assert!(!app.vault.collection().projects[&target].archived);
    click(&ctx, &mut app, "Archive / unarchive project…", Primary);
    click(&ctx, &mut app, "Archive project [Y]", Primary);
    assert!(
        app.vault.collection().projects[&target].archived
            && !app.vault.collection().projects[&child].archived
    );
    assert_eq!(
        app.vault.collection().projects[&target].parent,
        Some(parent)
    );
    assert_eq!(app.vault.collection().projects[&child].parent, Some(target));
    click(&ctx, &mut app, "Save (Ctrl+S)", Primary);
    assert_eq!(app.vault.collection().projects[&target].notes, "unsaved");
    assert!(app.vault.collection().projects[&target].archived);
    click(&ctx, &mut app, "Archived", Primary);
    click(&ctx, &mut app, "Parent / Move me", Secondary);
    click(&ctx, &mut app, "Unarchive project… [r]", Primary);
    click(&ctx, &mut app, "Unarchive project [Y]", Primary);
    assert!(!app.vault.collection().projects[&target].archived);
    Ok(())
}

#[test]
fn project_menus_target_the_clicked_row_without_changing_the_filter() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let (first, second) = vault.update(|c| {
        let first = c.add_project(Project {
            title: "One".into(),
            ..Default::default()
        });
        let second = c.add_project(Project {
            title: "Two".into(),
            ..Default::default()
        });
        Ok((first, second))
    })?;
    let mut app = Workspace::new(vault);
    let ctx = Context::default();
    click(&ctx, &mut app, "One", Primary);
    for (row, action, target, parent) in [
        ("Two", "Edit project [e]", Some(second), None),
        ("Two", "New child project [a]", None, Some(second)),
        ("All projects", "New project [Alt+P]", None, None),
    ] {
        click(&ctx, &mut app, row, Secondary);
        click(&ctx, &mut app, action, Primary);
        assert_eq!(app.filter.project, Some(first));
        let Draft::Project(id, project, _) = app.editor.as_ref().unwrap().updated() else {
            panic!("expected project editor")
        };
        assert_eq!((id, project.parent), (target, parent));
        app.finish(Action::Park)?;
    }
    Ok(())
}
