use eframe::egui::{Button, Context, Modal, TextEdit};
use snepit::Vault;
use std::path::Path;

#[derive(Default)]
pub struct ExportDialog {
    path: String,
    confirmed: bool,
    error: String,
    done: bool,
}

impl ExportDialog {
    /// True when the dialog should close. No filesystem access until explicit confirmation.
    pub fn show(&mut self, ctx: &Context, vault: &Vault) -> bool {
        let response = Modal::new("export vault dialog".into()).show(ctx, |ui| {
            ui.set_max_width(425.0);
            if self.done {
                ui.heading("Export complete");
                ui.label(format!("Created a local Git repository at {}", self.path));
                return ui.button("Close").clicked();
            }
            ui.heading("Export vault to Git");
            ui.strong("This copy is not encrypted.");
            ui.label("Saved snippets (including archived ones), projects, notes and contexts will be readable in the files and in Git history. Deleting a file later does not erase the commit. Do not push or share this repository if it contains secrets.");
            ui.label("Only the current saved versions are exported. Drafts, scratch text, deleted items and prior revisions stay in the vault.");
            ui.separator();
            ui.label("New folder (absolute path inside an existing private folder)");
            if ui.add(TextEdit::singleline(&mut self.path).desired_width(400.0)).changed() {
                self.error.clear();
                self.confirmed = false;
            }
            ui.checkbox(&mut self.confirmed, "I understand this repository may expose secrets.");
            if !self.error.is_empty() { ui.colored_label(ui.visuals().error_fg_color, &self.error); }
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { return true; }
                if ui.add_enabled(self.confirmed && !self.path.is_empty(), Button::new("Export plaintext")).clicked() {
                    match vault.export_plaintext(Path::new(&self.path)) {
                        Ok(()) => self.done = true,
                        Err(e) => self.error = format!("{e:#}"),
                    }
                }
                false
            }).inner
        });
        response.inner || response.should_close()
    }
}
