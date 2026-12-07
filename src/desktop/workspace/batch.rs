use super::*;
use projects::Picker;
use snepit::{model::ItemTarget, query::move_destinations};

pub(super) struct SnippetMove {
    ids: Vec<Id>,
    picker: Picker<Option<Id>>,
}

impl Workspace {
    pub(super) fn move_picker(&mut self, ids: Vec<Id>) {
        let Some(&first) = ids.first() else { return };
        let choices = move_destinations(
            self.vault.collection(),
            ItemTarget::Snippet(first),
            self.filter.sort,
        )
        .collect();
        let title = if ids.len() == 1 {
            "Move snippet to project".into()
        } else {
            format!("Move {} snippets to project", ids.len())
        };
        let mut picker = Picker::new(title, choices);
        picker.focus_search();
        self.snippet_move = Some(SnippetMove { ids, picker });
    }

    pub(super) fn show_snippet_move(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.snippet_move.take() else {
            return;
        };
        let escape = pressed(ctx, Modifiers::NONE, Key::Escape);
        let response = egui::Modal::new("move snippets".into()).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 48.0).clamp(1.0, 400.0));
            ui.set_max_height((ctx.screen_rect().height() - 64.0).clamp(1.0, 340.0));
            let dest = dialog.picker.show(ui);
            (dest, ui.button("Cancel [Esc]").clicked())
        });
        let (dest, cancel) = response.inner;
        if !(escape || cancel || response.should_close()) {
            if let Some(dest) = dest {
                match self.vault.move_snippets(&dialog.ids, dest) {
                    Ok(()) => {
                        for id in &dialog.ids {
                            if self.marks.contains(*id) {
                                self.marks.toggle(*id);
                            }
                        }
                        self.project_changed("Move saved.");
                    }
                    Err(e) => self.message = format!("Move failed: {e:#}"),
                }
            } else {
                self.snippet_move = Some(dialog);
                return;
            }
        }
        ctx.memory_mut(|m| m.stop_text_input());
        ctx.request_repaint();
    }

    pub(super) fn sync_marks(&mut self, ids: &Rc<[Id]>) {
        if !self
            .mark_scope
            .as_ref()
            .is_some_and(|prev| Rc::ptr_eq(prev, ids))
        {
            self.marks.retain_visible(ids);
            self.mark_scope = Some(Rc::clone(ids));
        }
    }

    fn request_batch_delete(&mut self) {
        if self.marks.count() > 0 {
            self.confirmation = Some(VaultAction::DeleteMarked(self.marks.ids().collect()));
        }
    }

    pub(crate) fn bulk_menu(&mut self, ui: &mut egui::Ui) {
        let ids = self.browser.snippets(&self.vault, &self.filter);
        self.sync_marks(&ids);
        let selected = self.selected.filter(|id| ids.contains(id));
        let count = self.marks.count();
        ui.weak("Bulk actions · Snippets");
        let mut action = |enabled, label: &str, shortcut| {
            let clicked = ui
                .add_enabled(enabled, egui::Button::new(label).shortcut_text(shortcut))
                .clicked();
            if clicked {
                ui.close_menu();
            }
            clicked
        };
        if action(selected.is_some(), "Toggle mark", "B")
            && let Some(id) = selected
        {
            self.marks.toggle(id);
        }
        if action(!ids.is_empty(), "Mark all matches", "Ctrl+A") {
            self.marks.select_all(&ids);
        }
        if action(count > 0, &format!("Move marked ({count})…"), "M") {
            self.move_picker(self.marks.ids().collect());
        }
        if action(count > 0, &format!("Delete marked ({count})…"), "Shift+D") {
            self.request_batch_delete();
        }
        if action(count > 0, "Clear marks", "Esc") {
            self.marks.clear();
        }
    }

    pub(super) fn batch_keys(&mut self, ctx: &egui::Context, ids: &[Id]) -> bool {
        if pressed(ctx, Modifiers::CTRL, Key::A) {
            self.marks.select_all(ids);
        } else if pressed(ctx, Modifiers::NONE, Key::B) {
            if let Some(id) = self.selected {
                self.marks.toggle(id);
            }
        } else if pressed(ctx, Modifiers::NONE, Key::M) || pressed(ctx, Modifiers::SHIFT, Key::M) {
            let ids = if self.marks.count() == 0 {
                self.selected.into_iter().collect()
            } else {
                self.marks.ids().collect()
            };
            self.move_picker(ids);
        } else if pressed(ctx, Modifiers::SHIFT, Key::B)
            || (self.marks.count() != 0 && pressed(ctx, Modifiers::SHIFT, Key::D))
        {
            self.request_batch_delete();
        } else if self.marks.count() != 0 && pressed(ctx, Modifiers::NONE, Key::Escape) {
            self.marks.clear();
        } else {
            return false;
        }
        ctx.request_repaint();
        true
    }
}
