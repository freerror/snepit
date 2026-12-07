use super::{projects::Picker, *};

pub(super) enum RecoveryPicker {
    Loading,
    Ready(Picker<Id>),
}

impl Workspace {
    pub(super) fn open_recovery(&mut self) {
        self.pane = Pane::Snippets;
        self.recovery = Some(RecoveryPicker::Loading);
    }

    pub(super) fn show_recovery(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.recovery.take() else {
            return;
        };
        let result = (|| -> Result<()> {
            if matches!(state, RecoveryPicker::Loading) {
                self.history.load_index(&self.vault, ctx)?;
                if let Some(rows) = self.vault.cached_deleted_snippets() {
                    let choices: Vec<_> = rows
                        .map(|(id, title)| (id, format!("{title} (#{id})")))
                        .collect();
                    if choices.is_empty() {
                        self.message = "No deleted snippets to recover.".into();
                        return Ok(());
                    }
                    let mut picker = Picker::new("Recover a deleted snippet", choices);
                    picker.focus_search();
                    state = RecoveryPicker::Ready(picker);
                }
            }
            let escape = pressed(ctx, Modifiers::NONE, Key::Escape);
            let response = egui::Modal::new("deleted snippets".into()).show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 48.0).clamp(1.0, 400.0));
                ui.set_max_height((ctx.screen_rect().height() - 64.0).clamp(1.0, 340.0));
                let selected = match &mut state {
                    RecoveryPicker::Loading => {
                        ui.label("Loading deleted snippets…");
                        None
                    }
                    RecoveryPicker::Ready(picker) => picker.show(ui),
                };
                (selected, ui.button("Cancel [Esc]").clicked())
            });
            let (selected, cancel) = response.inner;
            if !(escape || cancel || response.should_close()) {
                if let Some(id) = selected {
                    let plan = self.vault.prepare_snippet_recovery(id)?;
                    self.confirmation = Some(VaultAction::RecoverSnippet(Rc::new(plan)));
                } else {
                    self.recovery = Some(state);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.message = format!("{e:#}");
        }
        if self.recovery.is_none() {
            ctx.memory_mut(|m| m.stop_text_input());
            ctx.request_repaint();
        }
    }
}
