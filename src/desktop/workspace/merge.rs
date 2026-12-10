use super::Workspace;
use eframe::egui;

impl Workspace {
    pub fn mirror_enabled(&self) -> bool { self.sync.is_some() }

    pub fn review_mirror(&mut self) {
        let Some(session) = &self.sync else { return; };
        match session.review(&self.vault) {
            Ok(review) => self.merge = Some(review),
            Err(e) => self.message = format!("Cannot review mirror: {e:#}"),
        }
    }

    pub(super) fn poll_mirror(&mut self) {
        let Some(session) = &mut self.sync else { return; };
        match session.poll(&mut self.vault) {
            Ok(Some(update)) => {
                if let snepit::SyncUpdate::Review(review) = update { self.merge = Some(review); }
                let count = self.vault.collection().contexts.len();
                self.filter.context = self.filter.context.filter(|&i| i < count);
                if matches!(self.nav, super::Nav::Context(Some(i)) if i >= count) { self.nav = super::Nav::Context(None); }
                self.project_changed(if self.merge.is_some() { "Mirror changes need review." } else { "Vault synced." });
            }
            Ok(None) => {},
            Err(e) => self.message = format!("{e:#}"),
        }
    }

    pub fn start_merge(&mut self, frame: &eframe::Frame) {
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
