use super::{code, menu::command, rows};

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
    pub focused: bool,
    dialog: Option<Dialog>,
    copy_error: Option<String>,
}

enum Dialog {
    Content {
        title: String,
        body: String,
        language: &'static str,
        copy: CopyMode,
    },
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
        if let Some(rows) = vault.cached_history(id)? {
            self.entries = rows.into_iter().map(|r| (version_label(&r), r)).collect();
            self.target = Some(id);
        } else if let Some(job) = vault.history_job() {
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

    pub fn panel(&mut self, ui: &mut egui::Ui, vault: &Vault, id: Id) -> Result<()> {
        if self.error.is_none()
            && let Err(e) = self.sync(vault, id, ui.ctx())
        {
            self.error = Some(format!("Could not load history: {e:#}"));
        }
        let scope = ui.scope(|ui| {
            ui.heading(if self.focused {
                "History (focused)"
            } else {
                "History (H)"
            });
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
            self.list(ui, vault, id)
        });
        if !self.modal_open() && ui.input(|i| i.pointer.any_pressed()) {
            self.focused = ui.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|p| scope.response.rect.contains(p))
            });
        }
        scope.inner
    }

    fn list(&mut self, ui: &mut egui::Ui, vault: &Vault, id: Id) -> Result<()> {
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .desired_width(f32::INFINITY)
                .hint_text("Find revision (/)"),
        );
        if search.changed() {
            self.cursor = 0;
        }
        if search.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            search.surrender_focus();
        }
        let keys = self.focused && !self.modal_open() && !ui.ctx().wants_keyboard_input();
        if keys && pressed(ui.ctx(), Modifiers::NONE, Key::Slash) {
            search.request_focus();
        }
        let matches: Vec<_> = self
            .entries
            .iter()
            .filter(|(label, _)| fuzzy(&self.query, label))
            .collect();
        if matches.is_empty() {
            ui.weak("No matching revisions.");
            return Ok(());
        }
        ui.weak("↑/k  ↓/j select · gg/G first/last · h/Esc back");
        let old = self.cursor;
        if keys {
            self.cursor = navigate(
                ui.ctx(),
                self.cursor,
                matches.len() - 1,
                &mut self.pending_g,
            );
        } else {
            self.pending_g = false;
        }
        self.cursor = self.cursor.min(matches.len() - 1);
        let mut action = None;
        let mut menu_open = false;
        for (index, (label, _)) in matches.iter().enumerate() {
            let response = rows::row(ui, index == self.cursor, label, None);
            if index == self.cursor && old != self.cursor {
                response.scroll_to_me(None);
            }
            if response.clicked() || response.secondary_clicked() {
                response.surrender_focus();
                self.cursor = index;
                self.focused = true;
            }
            menu_open |= response
                .context_menu(|ui| {
                    if let Some(chosen) = revision_menu(ui) {
                        self.cursor = index;
                        action = Some(chosen);
                    }
                })
                .is_some();
        }
        if keys && !menu_open && action.is_none() {
            action = revision_key(ui.ctx());
        }
        if let Some(action) = action {
            self.focused = true;
            self.copy_error = None;
            self.dialog = Some(dialog(vault, id, &matches[self.cursor].1, action)?);
        }
        Ok(())
    }

    pub fn show_dialog(&mut self, ctx: &egui::Context, vault: &mut Vault) -> Result<bool> {
        let Some(dialog) = &self.dialog else {
            return Ok(false);
        };
        let response = egui::Modal::new("revision dialog".into()).show(ctx, |ui| {
            match dialog {
                Dialog::Content { title, body, language, copy } => {
                    ui.set_width((ctx.screen_rect().width() * 0.75).min(900.0));
                    ui.heading(title);
                    egui::ScrollArea::both().max_height(ctx.screen_rect().height() * 0.65).show(ui, |ui| { ui.label(code::layout(ui, body, language)); });
                    let target = super::feedback::Target::Revision;
                    if ui.add(egui::Button::new("Copy (y)").selected(super::feedback::pressed(ctx, target))).clicked() || pressed(ctx, Modifiers::NONE, Key::Y) {
                        self.copy_error = copy.render(vault.collection(), body).map(|text| super::feedback::copy(ctx, text, target)).err().map(|e| e.to_string());
                    }
                    if let Some(error) = &self.copy_error { ui.label(error); }
                    (ui.button("Close (Esc)").clicked(), false)
                }
                Dialog::Restore(rev) => {
                    ui.heading("Restore snippet content?");
                    ui.label(format!("Restore the body from {} as a new revision? Other properties and later revisions are kept.", version_label(rev)));
                    let yes = ui.button("Restore (y)").clicked() || pressed(ctx, Modifiers::NONE, Key::Y);
                    (ui.button("Cancel (n/Esc)").clicked() || pressed(ctx, Modifiers::NONE, Key::N), yes)
                }
            }
        });
        let (close, yes) = response.inner;
        if yes && let Some(Dialog::Restore(rev)) = self.dialog.take() {
            vault.restore_body(&rev)?;
            self.invalidate();
            return Ok(true);
        }
        if close || response.should_close() {
            self.dialog = None;
        }
        Ok(false)
    }
}

fn pressed(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|i| i.modifiers == modifiers && i.consume_key(modifiers, key))
}

fn navigate(ctx: &egui::Context, cursor: usize, last: usize, pending_g: &mut bool) -> usize {
    if pressed(ctx, Modifiers::NONE, Key::G) {
        *pending_g = !*pending_g;
        return if *pending_g { cursor } else { 0 };
    }
    if ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key { pressed: true, .. }
                    | egui::Event::PointerButton { pressed: true, .. }
            )
        })
    }) {
        *pending_g = false;
    }
    if pressed(ctx, Modifiers::SHIFT, Key::G) {
        last
    } else if pressed(ctx, Modifiers::NONE, Key::ArrowDown) || pressed(ctx, Modifiers::NONE, Key::J)
    {
        (cursor + 1).min(last)
    } else if pressed(ctx, Modifiers::NONE, Key::ArrowUp) || pressed(ctx, Modifiers::NONE, Key::K) {
        cursor.saturating_sub(1)
    } else {
        cursor
    }
}

const REVISION_ACTIONS: [(Action, &str, Modifiers, Key); 3] = [
    (
        Action::Preview,
        "Preview [Enter/v]",
        Modifiers::NONE,
        Key::V,
    ),
    (Action::Compare, "Compare [x]", Modifiers::NONE, Key::X),
    (
        Action::Restore,
        "Restore [Shift+R]",
        Modifiers::SHIFT,
        Key::R,
    ),
];

fn revision_menu(ui: &mut egui::Ui) -> Option<Action> {
    let mut action = None;
    for (kind, label, mods, key) in REVISION_ACTIONS {
        if command(ui, label, mods, key) {
            action = Some(kind);
        }
    }
    if pressed(ui.ctx(), Modifiers::NONE, Key::Enter) {
        ui.close_menu();
        action = Some(Action::Preview);
    }
    action
}

fn revision_key(ctx: &egui::Context) -> Option<Action> {
    if pressed(ctx, Modifiers::NONE, Key::Enter) {
        return Some(Action::Preview);
    }
    REVISION_ACTIONS
        .into_iter()
        .find_map(|(kind, _, mods, key)| pressed(ctx, mods, key).then_some(kind))
}

fn dialog(vault: &Vault, id: Id, revision: &Revision, action: Action) -> Result<Dialog> {
    if matches!(action, Action::Restore) {
        return Ok(Dialog::Restore(revision.clone()));
    }
    let old = vault.version(revision)?;
    if matches!(action, Action::Preview) {
        return Ok(Dialog::Content {
            title: format!("{} · {}", old.title, version_label(revision)),
            language: code::snippet_language(&old),
            copy: CopyMode::for_snippet(id, &old),
            body: old.body,
        });
    }
    let current = vault
        .collection()
        .snippets
        .get(&id)
        .context("Snippet no longer exists")?;
    let body = if current.body == old.body {
        "No content differences.".into()
    } else {
        TextDiff::from_lines(&old.body, &current.body)
            .unified_diff()
            .header("selected revision", "current content")
            .to_string()
    };
    Ok(Dialog::Content {
        title: "Compare content".into(),
        language: code::PLAIN,
        copy: CopyMode::Literal,
        body,
    })
}
