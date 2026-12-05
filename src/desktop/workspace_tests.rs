use super::*;
use egui::{Context, Event, FullOutput, Modifiers, PointerButton, RawInput, Rect};

#[cfg(windows)]
use crate::windows_acl;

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
    let pos = frame(ctx, app, vec![])
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.pos + t.galley.size() / 2.)
            }
            _ => None,
        })
        .nth(n)
        .unwrap_or_else(|| panic!("missing {label} #{n}"));
    let event = |pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, app, vec![Event::PointerMoved(pos), event(true)]);
    frame(ctx, app, vec![event(false)])
}

fn vault_fixture() -> Result<(tempfile::TempDir, Vault)> {
    let temp = tempfile::tempdir()?;
    #[cfg(windows)]
    windows_acl::fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    let vault = Vault::init(
        &temp.path().join("vault.git"),
        String::from("project fixture passphrase").into(),
    )?;
    Ok((temp, vault))
}

#[test]
fn row_copy_uses_the_clicked_snippet_and_leaves_selection_alone() -> Result<()> {
    let (_temp, mut vault) = vault_fixture()?;
    let literal = "line one\r\n{% include \"99\" %}\r\n";
    let mut first = 0;
    vault.update(|c| {
        first = c.add_snippet(Snippet {
            title: "A".into(),
            body: literal.into(),
            ..Default::default()
        });
        for (title, body) in [
            ("B", format!("before {{% include \"{first}\" %}} after")),
            ("C", "{% include \"99\" %}".into()),
        ] {
            c.add_snippet(Snippet {
                title: title.into(),
                body,
                expand_on_copy: true,
                ..Default::default()
            });
        }
        Ok(())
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

#[test]
fn context_actions_use_the_clicked_snippet_and_revision() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let mut target = 0;
    vault.update(|c| {
        c.add_snippet(Snippet {
            title: "First".into(),
            ..Default::default()
        });
        target = c.add_snippet(Snippet {
            title: "Second".into(),
            body: "earlier".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    vault.update(|c| {
        c.snippets.get_mut(&target).unwrap().body = "current".into();
        Ok(())
    })?;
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
    assert!(app.vault.collection().snippets[&target].archived);
    app.filter.archived = true;
    let rev = app.vault.history(target)?.pop().unwrap();
    let label = snepit::revision_labels::version_label(&rev);
    click(&ctx, &mut app, &label, Secondary);
    click(&ctx, &mut app, "Restore [Shift+R]", Primary);
    assert_eq!(app.vault.collection().snippets[&target].body, "current");
    click(&ctx, &mut app, "Restore (y)", Primary);
    assert_eq!(app.vault.collection().snippets[&target].body, "earlier");
    Ok(())
}

#[test]
fn project_menus_target_the_clicked_row_without_changing_the_filter() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let (_temp, mut vault) = vault_fixture()?;
    let (mut first, mut second) = (0, 0);
    vault.update(|c| {
        first = c.add_project(Project {
            title: "One".into(),
            ..Default::default()
        });
        second = c.add_project(Project {
            title: "Two".into(),
            ..Default::default()
        });
        Ok(())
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
        let Draft::Project(id, project) = app.editor.as_ref().unwrap().updated() else {
            panic!("expected project editor")
        };
        assert_eq!((id, project.parent), (target, parent));
        app.finish(Action::Park)?;
    }
    Ok(())
}
