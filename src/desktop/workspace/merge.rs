use super::Workspace;
use eframe::egui;

impl Workspace {
    pub fn start_merge(&mut self, frame: &eframe::Frame) {
        if self.merge.is_some()
            || self.editor.is_some()
            || self.context_editor.is_some()
            || self.fill.is_some()
            || self.project_dialog.is_some()
            || self.snippet_move.is_some()
            || self.confirmation_open()
            || self.history.modal_open()
        {
            self.message = "Finish the current editor or dialog before merging.".into();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Merge from another copy of this vault")
            .pick_folder()
        else {
            return;
        };
        match self.vault.prepare_merge(&path) {
            Ok(review) => {
                self.merge = Some(review);
                self.message.clear();
            }
            Err(e) => self.message = format!("Cannot merge: {e:#}"),
        }
    }

    pub(super) fn show_merge(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut review) = self.merge.take() else {
            return false;
        };
        enum Action {
            Local,
            Incoming,
            Apply,
            Defer,
            Cancel,
        }
        let mut action = None;
        let dialog = egui::Modal::new("vault merge".into()).show(ctx, |ui| {
            ui.heading("Merge from vault");
            ui.label(review.summary());
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            if let Some(c) = review.current() {
                ui.label(format!(
                    "{} conflict(s) remaining · {}",
                    review.remaining(),
                    c.label
                ));
                egui::ScrollArea::both()
                    .id_salt((&c.label, review.remaining()))
                    .max_height(ctx.screen_rect().height() * 0.5)
                    .max_width(ctx.screen_rect().width() * 0.7)
                    .show(ui, |ui| {
                        ui.monospace(&c.diff);
                    });
                ui.horizontal(|ui| {
                    if ui.button("Keep local").clicked() {
                        action = Some(Action::Local);
                    }
                    if ui.button("Take incoming").clicked() {
                        action = Some(Action::Incoming);
                    }
                });
            } else if ui.button("Apply").clicked() {
                action = Some(Action::Apply);
            }
            ui.horizontal(|ui| {
                if ui.button("Defer review").clicked() {
                    action = Some(Action::Defer);
                }
                if ui.button("Cancel").clicked() {
                    action = Some(Action::Cancel);
                }
            });
        });
        if dialog.should_close() {
            action = Some(Action::Cancel);
        }
        match action {
            Some(Action::Apply) => match self.vault.apply_merge(&review) {
                Ok(()) => {
                    self.filter = Default::default();
                    self.marks.clear();
                    self.project_changed(review.summary());
                    return true;
                }
                Err(e) => self.message = format!("Merge not applied: {e:#}"),
            },
            Some(Action::Cancel) => match self.vault.cancel_merge(&review) {
                Ok(()) => {
                    self.message = "Merge cancelled; vault unchanged".into();
                    return true;
                }
                Err(e) => self.message = format!("Could not discard deferred choices: {e:#}"),
            },
            Some(Action::Defer) => match self.vault.defer_merge(&review) {
                Ok(()) => {
                    self.message = "Review deferred. Select the same vault to resume.".into();
                    return true;
                }
                Err(e) => self.message = format!("Review not saved: {e:#}"),
            },
            Some(Action::Local) => review.choose(false),
            Some(Action::Incoming) => review.choose(true),
            None => {}
        }
        self.merge = Some(review);
        true
    }
}
