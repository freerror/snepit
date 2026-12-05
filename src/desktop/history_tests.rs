use super::*;
use snepit::model::Snippet;
use zeroize::Zeroizing;

#[path = "../../tests/support/windows_acl.rs"]
mod windows_acl;

struct Screen {
    ctx: egui::Context,
    history: History,
    vault: Vault,
    id: Id,
}

impl Screen {
    fn assert_preview_copy(&mut self, source: &str) {
        assert!(
            matches!(&self.history.dialog, Some(Dialog::Content {body, language, ..}) if body == source && *language == "TOML")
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
        let mut input = egui::RawInput::default();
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
        self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.history.panel(ui, &self.vault, self.id).unwrap()
            });
            self.history.show_dialog(ctx, &mut self.vault).unwrap();
        })
    }
}

#[test]
fn revisions_load_on_selection_and_restore_only_on_confirmation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    windows_acl::fixture_acl(temp.path(), "(OI)(CI)F", false)?;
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
    screen.history.focused = true;
    screen.frame(Some((Modifiers::NONE, Key::J)));
    assert_eq!(screen.history.cursor, 1);
    assert!(!screen.history.modal_open());
    screen.frame(Some((Modifiers::NONE, Key::V)));
    let source = format!("old {{% include \"{other}\" %}}\n");
    screen.assert_preview_copy(&source);
    screen.frame(Some((Modifiers::NONE, Key::Escape)));
    screen.frame(Some((Modifiers::NONE, Key::X)));
    assert!(
        matches!(&screen.history.dialog, Some(Dialog::Content {body, ..}) if body.contains(&format!("-{source}+new")))
    );
    screen.frame(None);
    screen.frame(Some((Modifiers::NONE, Key::Escape)));
    screen.frame(Some((Modifiers::SHIFT, Key::R)));
    assert!(matches!(screen.history.dialog, Some(Dialog::Restore(_))));
    screen.frame(Some((Modifiers::NONE, Key::N)));
    assert_eq!(screen.vault.history(id)?.len(), 2);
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
