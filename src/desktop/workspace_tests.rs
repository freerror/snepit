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
    let pos = frame(ctx, app, vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.pos + t.galley.size() / 2.)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    let event = |pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, app, vec![Event::PointerMoved(pos), event(true)]);
    frame(ctx, app, vec![event(false)]);
}

#[test]
fn project_menus_target_the_clicked_row_without_changing_the_filter() -> Result<()> {
    use PointerButton::{Primary, Secondary};
    let temp = tempfile::tempdir()?;
    #[cfg(windows)]
    windows_acl::fixture_acl(temp.path(), "(OI)(CI)F", false)?;
    let mut vault = Vault::init(
        &temp.path().join("vault.git"),
        String::from("project fixture passphrase").into(),
    )?;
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
        ("Two", "Edit project", Some(second), None),
        ("Two", "New child project", None, Some(second)),
        ("All projects", "New project", None, None),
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
