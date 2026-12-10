use super::*;
use snepit::model::Snippet;
use zeroize::Zeroizing;

struct Screen {
    ctx: egui::Context,
    history: History,
    vault: Vault,
    id: Id,
}

impl Screen {
    fn assert_preview_copy(&mut self, source: &str) {
        assert!(
            matches!(&self.history.dialog, Some(Dialog::Content(viewer)) if viewer.body == source && viewer.language == "TOML")
        );
        let output = self.frame(Some((Modifiers::NONE, Key::Y)));
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::CopyText(s) if s == "old expanded\n"))
        );
    }

    fn frame(&mut self, key: Option<(Modifiers, Key)>) -> egui::FullOutput {
        self.input(key, None)
    }

    fn input(&mut self, key: Option<(Modifiers, Key)>, text: Option<&str>) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960., 640.),
            )),
            ..Default::default()
        };
        if let Some((modifiers, key)) = key {
            input.modifiers = modifiers;
            input.events.push(egui::Event::Key {
                key,
                modifiers,
                physical_key: None,
                pressed: true,
                repeat: false,
            });
        }
        if let Some(text) = text {
            input.events.push(egui::Event::Text(text.into()));
        }
        self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.history.panel(ui, &self.vault, self.id, true).unwrap()
            });
            self.history.show_dialog(ctx, &mut self.vault).unwrap();
        })
    }
}

#[test]
fn overflowing_revisions_paint_the_idle_scroll_thumb_at_the_dialog_edge() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut vault = Vault::init(
        &temp.path().join("layout.git"),
        "layout fixture passphrase".to_owned().into(),
    )?;
    let thumb = egui::Color32::from_rgb(23, 145, 79);
    for (width, line) in [(640.0, "short".into()), (1440.0, "long line ".repeat(100))] {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| {
            style.animation_time = 0.0;
            style.visuals.widgets.inactive.fg_stroke.color = thumb;
            style.visuals.widgets.inactive.bg_fill = thumb;
        });
        let mut history = History {
            dialog: Some(Dialog::Content(Viewer {
                caption: "Revision preview",
                title: "Example".into(),
                revision: "01234567".into(),
                body: (line + "\n").repeat(80),
                language: code::PLAIN,
                copy: CopyMode::Literal,
                error: None,
            })),
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 600.0),
            )),
            ..Default::default()
        };
        let mut frame = || {
            ctx.run(input.clone(), |ctx| {
                history.show_dialog(ctx, &mut vault).unwrap();
            })
        };
        frame(); // Measure and center the modal.
        frame(); // Reserve space for the required axes.
        let output = frame();
        let modal = ctx.memory(|m| m.area_rect("revision dialog").unwrap());
        let painted = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(r) if r.fill == thumb && r.rect.height() > r.rect.width() => {
                    Some(r.rect.intersect(shape.clip_rect))
                }
                _ => None,
            })
            .expect("vertical thumb should be visible without hovering");
        assert!(
            (modal.right() - painted.right()).abs() < 0.5,
            "dialog: {modal:?}, thumb: {painted:?}"
        );
    }
    Ok(())
}

#[test]
fn revisions_load_on_selection_and_restore_only_on_confirmation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("history.git");
    let key = || Zeroizing::new("history fixture passphrase".to_owned());
    let mut vault = Vault::init(&path, key())?;
    let (mut id, mut other) = (0, 0);
    vault.update(|c| {
        other = c.add_snippet(Snippet {
            title: "Other".into(),
            body: "expanded".into(),
            ..Default::default()
        });
        id = c.add_snippet(Snippet {
            title: "First.sh".into(),
            language: Some("TOML".into()),
            body: format!("old {{% include \"{other}\" %}}\n"),
            expand_on_copy: true,
            ..Default::default()
        });
        Ok(())
    })?;
    vault.update(|c| {
        let item = c.snippets.get_mut(&id).unwrap();
        item.expand_on_copy = false;
        item.language = None;
        item.title = "Current title".into();
        item.body = "new\n".into();
        Ok(())
    })?;
    drop(vault);
    let mut screen = Screen {
        ctx: Default::default(),
        history: Default::default(),
        vault: Vault::open(&path, key())?,
        id: other,
    };
    screen.frame(None); // Start indexing without a click, then change snippets while it runs.
    screen
        .history
        .worker
        .as_mut()
        .unwrap()
        .thread
        .take()
        .unwrap()
        .join()
        .unwrap();
    screen.id = id;
    screen.frame(None);
    assert_eq!(screen.history.entries.len(), 2);
    screen.frame(Some((Modifiers::NONE, Key::J)));
    assert_eq!(screen.history.cursor, 1);
    screen.frame(Some((Modifiers::NONE, Key::Slash)));
    screen.frame(Some((Modifiers::NONE, Key::Escape)));
    assert!(!screen.ctx.wants_keyboard_input());
    screen.frame(Some((Modifiers::NONE, Key::Slash)));
    // Shift+R is text here. Only the older “Captured” row matches R.
    screen.input(Some((Modifiers::SHIFT, Key::R)), Some("R"));
    assert_eq!(screen.history.query, "R");
    assert_eq!(screen.history.cursor, 0);
    assert!(!screen.history.modal_open());
    screen.frame(Some((Modifiers::NONE, Key::Enter))); // End search, don't preview.
    assert!(!screen.history.modal_open());
    screen.frame(Some((Modifiers::NONE, Key::V)));
    let source = format!("old {{% include \"{other}\" %}}\n");
    screen.assert_preview_copy(&source);
    screen.frame(Some((Modifiers::NONE, Key::Escape)));
    screen.frame(Some((Modifiers::NONE, Key::X)));
    assert!(
        matches!(&screen.history.dialog, Some(Dialog::Content(viewer)) if viewer.body.contains(&format!("-{source}+new")))
    );
    screen.frame(None);
    screen.frame(Some((Modifiers::NONE, Key::Escape)));
    for cancel in [Key::N, Key::Escape, Key::Enter] {
        screen.frame(Some((Modifiers::SHIFT, Key::R)));
        assert!(matches!(screen.history.dialog, Some(Dialog::Restore(_))));
        screen.frame(None); // Measure wrapped text before checking the anchored position.
        screen.frame(None);
        let card = screen
            .ctx
            .memory(|m| m.area_rect("vault confirmation"))
            .unwrap();
        assert!(
            card.center().distance(egui::pos2(480., 320.)) < 1.0,
            "{card:?}"
        );
        screen.frame(Some((Modifiers::NONE, cancel)));
        assert!(!screen.history.modal_open(), "{cancel:?}");
        assert_eq!(screen.vault.history(id)?.len(), 2);
        screen.frame(None);
    }
    screen.frame(Some((Modifiers::SHIFT, Key::R)));
    screen.frame(Some((Modifiers::NONE, Key::Y)));
    screen.frame(None);
    let restored = &screen.vault.collection().snippets[&id];
    assert_eq!(
        (&*restored.title, &*restored.body),
        ("Current title", source.as_str())
    );
    assert_eq!(screen.history.entries.len(), 3);
    screen.id = other;
    screen.frame(None);
    assert_eq!(screen.history.entries.len(), 1);
    Ok(())
}
