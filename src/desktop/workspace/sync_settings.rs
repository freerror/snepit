use super::Workspace;
use eframe::egui;
use zeroize::Zeroizing;

pub(super) struct Dialog {
    url: String,
    token: Zeroizing<String>,
    feedback: String,
}

enum Action {
    Connect,
    Disconnect,
    Cancel,
}

impl Workspace {
    pub fn open_sync_settings(&mut self) {
        let (url, feedback) = match self.vault.sync_address() {
            Ok(url) => (url.unwrap_or_default(), String::new()),
            Err(e) => (String::new(), format!("Cannot load settings: {e:#}")),
        };
        self.sync_dialog = Some(Dialog {
            url,
            token: Zeroizing::default(),
            feedback,
        });
    }

    pub(super) fn show_sync_settings(&mut self, ctx: &egui::Context) -> bool {
        let Some(form) = &mut self.sync_dialog else {
            return false;
        };
        let dialog = egui::Modal::new("sync settings".into()).show(ctx, |ui| {
            ui.heading("Sync settings");
            ui.label(if self.sync.is_some() { "This vault · sync enabled" } else { "This vault · local only" });
            ui.separator();
            ui.label("Mirror URL");
            ui.add(egui::TextEdit::singleline(&mut form.url).hint_text("https://sync.example.com"));
            ui.label("Bearer token");
            ui.add(egui::TextEdit::singleline(&mut *form.token).password(true).hint_text("Enter token to connect"));
            ui.small("Use the server token, not your vault passphrase.\nThe token is saved encrypted on this device.");
            if !form.feedback.is_empty() { ui.colored_label(ui.visuals().error_fg_color, &form.feedback); }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Save & connect").clicked() { Some(Action::Connect) }
                else if ui.button("Disconnect").on_hover_text("Save local-only mode. Keeps local and remote history.").clicked() { Some(Action::Disconnect) }
                else if ui.button("Cancel").clicked() { Some(Action::Cancel) }
                else { None }
            }).inner
        });
        let action = if dialog.should_close() {
            Some(Action::Cancel)
        } else {
            dialog.inner
        };
        let connection = match action {
            Some(Action::Connect) => Some((form.url.as_str(), form.token.as_str())),
            Some(Action::Disconnect) => None,
            Some(Action::Cancel) => {
                self.sync_dialog = None;
                return true;
            }
            None => return true,
        };
        match self.vault.configure_sync(&mut self.sync, connection) {
            Ok(()) => {
                self.message = if self.sync.is_some() {
                    "Settings saved. Connecting to mirror…"
                } else {
                    "Disconnected. This vault is local only."
                }
                .into();
                self.sync_dialog = None;
            }
            Err(e) => form.feedback = format!("{e:#}"),
        }
        true
    }
}
