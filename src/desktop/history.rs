use super::{
    code,
    confirm::{self, Accent, Decision, Prompt},
    menu::menu_owns_keys,
    navigation::{navigate, pressed},
    rows,
};
mod viewer;
use viewer::Viewer;

#[cfg(all(test, windows))]
#[path = "history_tests.rs"]
mod tests;
use anyhow::{Context, Result};
use eframe::egui::{self, Key, Modifiers};
use similar::TextDiff;
use snepit::{
    PreparedHistory, Revision, Vault, model::Id, query::fuzzy, revision_labels::version_label,
    template::CopyMode,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

struct Worker {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<PreparedHistory>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
pub struct History {
    worker: Option<Worker>,
    error: Option<String>,
    target: Option<Id>,
    entries: Vec<(String, Revision)>,
    cursor: usize,
    pending_g: bool,
    query: String,
    dialog: Option<Dialog>,
}

enum Dialog {
    Content(Viewer),
    Restore(Revision),
}

#[derive(Clone, Copy)]
enum Action {
    Preview,
    Compare,
    Restore,
}

impl History {
    pub fn invalidate(&mut self) {
        self.target = None;
        self.pending_g = false;
        self.cursor = 0;
        self.entries.clear();
    }

    fn sync(&mut self, vault: &Vault, id: Id, ctx: &egui::Context) -> Result<()> {
        if self.target == Some(id) {
            return Ok(());
        }
        self.invalidate();
        self.load_index(vault, ctx)?;
        if let Some(rows) = vault.cached_history(id)? {
            self.entries = rows.into_iter().map(|r| (version_label(&r), r)).collect();
            self.target = Some(id);
        }
        Ok(())
    }

    /// Drive the same background index for revision history and deleted-item recovery,
    /// including when there is no live snippet for the properties pane to display.
    pub(super) fn load_index(&mut self, vault: &Vault, ctx: &egui::Context) -> Result<()> {
        if let Some(worker) = &self.worker {
            match worker.result.try_recv() {
                Ok(result) => {
                    self.worker = None;
                    vault.accept_history(result?);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    anyhow::bail!("History worker stopped");
                }
            }
        }
        if let Some(job) = vault.history_job() {
            let (sender, result) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancel);
            let ctx = ctx.clone();
            let thread = thread::Builder::new()
                .name("snepit-history".into())
                .spawn(move || {
                    let _ = sender.send(job.run(|| stop.load(Ordering::Relaxed)));
                    ctx.request_repaint();
                })?;
            self.worker = Some(Worker {
                cancel,
                result,
                thread: Some(thread),
            });
        }
        Ok(())
    }

    pub fn modal_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn panel(&mut self, ui: &mut egui::Ui, vault: &Vault, id: Id, focused: bool) -> Result<()> {
        if self.error.is_none()
            && let Err(e) = self.sync(vault, id, ui.ctx())
        {
            self.error = Some(format!("Could not load history: {e:#}"));
        }
        ui.heading("History (H)");
        if let Some(error) = &self.error {
            ui.label(error);
            if ui.button("Retry").clicked() {
                self.error = None;
                ui.ctx().request_repaint();
            }
            return Ok(());
        }
        if self.target != Some(id) {
            ui.label("Loading revisions…");
            return Ok(());
        }
        let keys = self.search(ui, focused);
        if let Some((revision, action)) = self.list(ui, keys) {
            self.dialog = Some(dialog(vault, id, revision, action)?);
        }
        Ok(())
    }

    /// A frame that enters, edits or leaves search belongs to the text field.
    fn search(&mut self, ui: &mut egui::Ui, focused: bool) -> bool {
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .desired_width(f32::INFINITY)
                .hint_text("Find revision (/)"),
        );
        if search.changed() {
            self.cursor = 0;
        }
        if search.changed() || search.interact_pointer_pos().is_some() {
            // A click, text and Enter can arrive together, leaving no focused widget
            // by the time the workspace checks its own shortcuts.
            ui.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, egui::Event::Key { pressed: true, .. }))
            });
            return false;
        }
        let ctx = ui.ctx();
        let menu = ctx.is_context_menu_open();
        let keys = !search.lost_focus()
            && !self.modal_open()
            && !ui.memory(|m| m.any_popup_open())
            && (menu || focused && !ctx.wants_keyboard_input());
        if keys && !menu && pressed(ctx, Modifiers::NONE, Key::Slash) {
            search.request_focus();
            return false;
        }
        keys
    }

    fn list(&mut self, ui: &mut egui::Ui, keys: bool) -> Option<(&Revision, Action)> {
        let matches: Vec<_> = self
            .entries
            .iter()
            .filter(|(label, _)| fuzzy(&self.query, label))
            .collect();
        let Some(last) = matches.len().checked_sub(1) else {
            ui.weak("No matching revisions.");
            return None;
        };
        ui.weak("↑/k  ↓/j select · gg/G first/last · h/Esc back");
        let old = self.cursor;
        let mut list_keys = keys && !ui.ctx().is_context_menu_open();
        if list_keys {
            self.cursor = navigate(ui.ctx(), old, last, &mut self.pending_g);
        } else {
            self.pending_g = false;
        }
        self.cursor = self.cursor.min(last);
        let mut action = None;
        for (index, (label, _)) in matches.iter().enumerate() {
            let response = rows::row(ui, index == self.cursor, label, None);
            if index == self.cursor && old != self.cursor {
                response.scroll_to_me(None);
            }
            if response.clicked() || response.secondary_clicked() {
                response.surrender_focus();
                self.cursor = index;
            }
            response.context_menu(|ui| {
                list_keys = false;
                self.cursor = index;
                action = revision_menu(ui, keys);
            });
        }
        if list_keys {
            action = revision_key(ui.ctx());
        }
        action.map(|kind| (&matches[self.cursor].1, kind))
    }

    pub fn show_dialog(&mut self, ctx: &egui::Context, vault: &mut Vault) -> Result<bool> {
        let Some(dialog) = &mut self.dialog else {
            return Ok(false);
        };
        match dialog {
            Dialog::Content(viewer) => {
                let response = egui::Modal::new("revision dialog".into())
                    .frame(
                        egui::Frame::popup(&ctx.style())
                            .inner_margin(0)
                            .stroke(egui::Stroke::NONE),
                    )
                    .show(ctx, |ui| viewer.show(ui, vault));
                if response.inner || response.should_close() {
                    self.dialog = None;
                }
            }
            Dialog::Restore(rev) => match confirm::show(
                ctx,
                Accent::Normal,
                Prompt::new(
                    "Restore snippet content?",
                    version_label(rev),
                    "Restore this revision’s body as a new revision. Other properties and later revisions are kept.",
                    "Restore content [Y]",
                ),
            ) {
                Decision::Pending => {}
                Decision::Cancel => self.dialog = None,
                Decision::Confirm => {
                    let result = vault.restore_body(rev);
                    self.dialog = None;
                    result?;
                    self.invalidate();
                    return Ok(true);
                }
            },
        }
        Ok(false)
    }
}

fn revision_menu(ui: &mut egui::Ui, keys: bool) -> Option<Action> {
    for (kind, label) in [
        (Action::Preview, "Preview [Enter/v]"),
        (Action::Compare, "Compare [x]"),
        (Action::Restore, "Restore [Shift+R]"),
    ] {
        if ui.button(label).clicked() {
            ui.close_menu();
            return Some(kind);
        }
    }
    if keys
        && menu_owns_keys(ui)
        && let Some(kind) = revision_key(ui.ctx())
    {
        ui.close_menu();
        return Some(kind);
    }
    None
}

fn revision_key(ctx: &egui::Context) -> Option<Action> {
    [
        (Modifiers::NONE, Key::Enter, Action::Preview),
        (Modifiers::NONE, Key::V, Action::Preview),
        (Modifiers::NONE, Key::X, Action::Compare),
        (Modifiers::SHIFT, Key::R, Action::Restore),
    ]
    .into_iter()
    .find_map(|(mods, key, action)| pressed(ctx, mods, key).then_some(action))
}

fn dialog(vault: &Vault, id: Id, revision: &Revision, action: Action) -> Result<Dialog> {
    if matches!(action, Action::Restore) {
        return Ok(Dialog::Restore(revision.clone()));
    }
    let old = vault.version(revision)?;
    let mut viewer = Viewer {
        caption: "Revision preview",
        revision: version_label(revision),
        language: code::snippet_language(&old),
        copy: CopyMode::for_snippet(id, &old),
        title: old.title,
        body: old.body,
        error: None,
    };
    if matches!(action, Action::Compare) {
        let current = vault
            .collection()
            .snippets
            .get(&id)
            .context("Snippet no longer exists")?;
        viewer.caption = "Revision compared with current content";
        viewer.language = code::PLAIN;
        viewer.copy = CopyMode::Literal;
        viewer.body = if current.body == viewer.body {
            "No content differences.".into()
        } else {
            TextDiff::from_lines(&viewer.body, &current.body)
                .unified_diff()
                .header("selected revision", "current content")
                .to_string()
        };
    }
    Ok(Dialog::Content(viewer))
}
