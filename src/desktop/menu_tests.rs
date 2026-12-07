use super::*;
use egui::{FullOutput, Key, Modifiers, Pos2, RawInput, Rect, Theme};

#[derive(Default)]
struct Screen {
    ctx: Context,
    menu: Menu,
    workspace: Option<Workspace>,
    text: String,
    escaped: bool,
}

impl Screen {
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(850., 500.))),
            events,
            ..Default::default()
        };
        self.ctx.run(input, |ctx| {
            self.menu.show(ctx, self.workspace.as_mut());
            self.escaped |= ctx.input(|i| i.key_pressed(Key::Escape));
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(TextEdit::singleline(&mut self.text).id(Id::new("field")));
            });
        })
    }

    fn click(&mut self, label: &str) -> FullOutput {
        let frame = self.frame(vec![]);
        let pos = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.pos + t.galley.size() / 2.)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"));
        let pointer = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), pointer(true)]);
        self.frame(vec![pointer(false)])
    }

    fn escape(&mut self) {
        self.frame(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!self.escaped, "Esc reached the underlying screen");
    }
}

#[test]
fn file_recovery_requires_an_unlocked_workspace_without_an_active_dialog() -> anyhow::Result<()> {
    let mut screen = Screen::default();
    screen.click("File");
    screen.click("Recover deleted snippet…");
    assert!(screen.menu.file_action.is_none());
    screen.escape();

    let temp = tempfile::tempdir()?;
    let vault = snepit::Vault::init(
        &temp.path().join("vault.git"),
        String::from("menu test passphrase").into(),
    )?;
    screen.workspace = Some(Workspace::new(vault));
    screen.click("File");
    screen.click("Recover deleted snippet…");
    assert!(matches!(
        screen.menu.file_action.take(),
        Some(FileAction::RecoverSnippet)
    ));
    screen.workspace.as_mut().unwrap().open_recovery();
    screen.click("File");
    screen.click("Recover deleted snippet…");
    assert!(screen.menu.file_action.is_none());
    Ok(())
}

#[test]
fn edit_menu_targets_the_original_field_and_selection() {
    let mut screen = Screen {
        text: "abc".into(),
        ..Default::default()
    };
    screen.frame(vec![]);
    let id = Id::new("field");
    screen.ctx.memory_mut(|m| m.request_focus(id));
    let mut state = TextEdit::load_state(&screen.ctx, id).unwrap();
    use egui::text::{CCursor, CCursorRange};
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(1), CCursor::new(3))));
    state.store(&screen.ctx, id);
    screen.click("Edit");
    let copy = screen.click("Copy");
    assert!(
        copy.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestCopy)
    );
    let output = screen.frame(vec![Event::Copy]);
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(s) if s == "bc"))
    );
    screen.click("Edit");
    let paste = screen.click("Paste");
    assert!(
        paste.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::RequestPaste)
    );
    screen.frame(vec![Event::Paste("x".into())]);
    assert_eq!(screen.text, "ax");
}

#[test]
fn view_switches_theme_and_escape_only_closes_help_or_menu() {
    let mut screen = Screen::default();
    use snepit::appearance::{Mode, Scheme, THEMES};
    for scheme in Scheme::ALL {
        screen.click("View");
        screen.click("Light mode");
        screen.click("View");
        screen.click(scheme.name());
        for (theme, mode) in [(Theme::Light, Mode::Light), (Theme::Dark, Mode::Dark)] {
            if theme == Theme::Dark {
                screen.click("View");
                screen.click("Dark mode");
            }
            assert_eq!(screen.ctx.theme(), theme);
            let style = screen.ctx.style();
            let v = &style.visuals;
            let [r, g, b] = THEMES.accent(scheme, mode);
            assert_eq!(v.hyperlink_color, egui::Color32::from_rgb(r, g, b));
            for surface in [
                v.panel_fill,
                v.window_fill,
                v.extreme_bg_color,
                v.code_bg_color,
                v.selection.bg_fill,
            ] {
                assert!(surface.r() == surface.g() && surface.g() == surface.b());
            }
        }
    }
    screen.click("View");
    screen.click("Default");
    assert_eq!(
        screen.ctx.style().visuals.hyperlink_color,
        egui::Visuals::dark().hyperlink_color
    );
    screen.click("Help");
    screen.click("Shortcuts");
    assert!(matches!(screen.menu.help, Some(Help::Shortcuts)));
    screen.frame(vec![]);
    screen.escape();
    assert!(screen.menu.help.is_none());
    screen.click("File");
    screen.click("Export vault…"); // Locked vault: stays open, no command.
    assert!(screen.menu.export.is_none());
    screen.escape();
}
