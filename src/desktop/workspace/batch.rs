use super::*;

impl Workspace {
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
            self.confirmation = Some(DestructiveAction::DeleteMarked(self.marks.ids().collect()));
        }
    }

    pub(super) fn batch_toolbar(&mut self, ui: &mut egui::Ui, ids: &[Id]) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!ids.is_empty(), egui::Button::new("Mark all"))
                .on_hover_text(
                    "Ctrl+A marks all visible snippets. Use Ctrl+click or b to toggle one.",
                )
                .clicked()
            {
                self.marks.select_all(ids);
            }
            let count = self.marks.count();
            if count != 0 {
                if ui.button(format!("Delete marked ({count})…")).clicked() {
                    self.request_batch_delete();
                }
                if ui.button("Clear marks").clicked() {
                    self.marks.clear();
                }
            }
        });
    }

    pub(super) fn batch_keys(&mut self, ctx: &egui::Context, ids: &[Id]) -> bool {
        if pressed(ctx, Modifiers::CTRL, Key::A) {
            self.marks.select_all(ids);
        } else if pressed(ctx, Modifiers::NONE, Key::B) {
            if let Some(id) = self.selected {
                self.marks.toggle(id);
            }
        } else if pressed(ctx, Modifiers::SHIFT, Key::B) || pressed(ctx, Modifiers::SHIFT, Key::D) {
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
