use eframe::egui::{self, Button, Context, Event, Id, TextEdit, Ui, ViewportCommand};

use super::export::ExportDialog;
use super::workspace::Workspace;

pub enum FileAction {
    Merge,
    SyncSettings,
    ReviewMirror,
    RecoverSnippet,
}

#[derive(Default)]
pub struct Menu {
    #[cfg(windows)]
    pub tray: super::tray::Tray,
    scheme: Option<snepit::appearance::Scheme>,
    field: Option<Id>,
    clipboard_focus: Option<Id>,
    help: Option<Help>,
    export: Option<ExportDialog>,
    pub file_action: Option<FileAction>,
}

#[derive(Clone, Copy)]
enum Help {
    Shortcuts,
    Templates,
    About,
}

impl Menu {
    #[cfg(windows)]
    pub fn take_search_request(&self) -> bool {
        self.help.is_none() && self.export.is_none() && self.tray.take_search_request()
    }

    pub fn configured(ctx: &Context) -> Self {
        use snepit::appearance::{Mode, THEMES};
        let scheme = THEMES.scheme;
        super::theme::apply(ctx, scheme);
        if let Some(mode) = THEMES.mode {
            ctx.set_theme(match mode { Mode::Dark => egui::Theme::Dark, Mode::Light => egui::Theme::Light });
        }
        Self { scheme, ..Self::default() }
    }

    pub fn show(&mut self, ctx: &Context, mut workspace: Option<&mut Workspace>) {
        if let Some(id) = self.clipboard_focus.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let bar_active = egui::TopBottomPanel::top("application menu")
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| self.bar(ui, workspace.as_deref_mut())).inner
            })
            .inner;
        let help_active = self.help.is_some();
        if let Some(help) = self.help {
            let response = egui::Modal::new("help dialog".into()).show(ctx, |ui| {
                match help {
                    Help::Shortcuts => shortcuts(ui),
                    Help::Templates => {
                        ui.heading("Snippet templates");
                        ui.label("Find the snippet ID in Properties. In the snippet that will include it, check “Template” and use the ID like this:");
                        ui.monospace("Before {% include \"cc22af8a-a8b3-4152-955e-290dfc853f41\" %} after");
                        ui.label("Copy content (y) expands includes, including nested templates. The editor and previews show the saved source. Copying a revision uses that version’s source with today’s referenced snippets.");
                        ui.label("Use {{ tab() }} to move to the next field or {{ enter() }} to submit. Windows Shift+T presses and releases each key; copying or saving the rendered text omits these actions. Ordinary tabs and line breaks are preserved.");
                        ui.label("Use {{ now }} or {{ today }} for the local timestamp (YYYYddmmTHHMMSS) or date (YYYY-MM-DD). A declaration on its own line adds no blank line. Declare a local constant before use: {% let name = \"value\" %}{{ name }}. With Template off, copy is literal.");
                        ui.monospace(r#"{% let author = input("Author", true) %}git log --author="{{ author }}""#);
                        ui.label("Press y or click the copy icon to fill templates with inputs. input(label, required[, default]) asks once per name; matching declarations in includes share the answer. Blank uses the default, or is empty for optional inputs. Values are literal: supply your own shell quoting. Confirm the preview and title to save a new non-template snippet and copy its body. Cancel changes nothing.");
                    }
                    Help::About => {
                        ui.heading("About Snepit");
                        ui.label(concat!("Version ", env!("CARGO_PKG_VERSION")));
                        ui.label("An offline, encrypted snippet vault with revision history.");
                    }
                }
                ui.separator();
                ui.button("Close (Esc)").clicked()
            });
            if response.inner || response.should_close() {
                self.help = None;
            }
        }
        let vault = workspace.as_deref().map(Workspace::vault);
        let exporting = self.export.is_some();
        if let (Some(dialog), Some(vault)) = (&mut self.export, vault)
            && dialog.show(ctx, vault)
        {
            self.export = None;
        }
        #[cfg(windows)]
        let bar_active = self.tray.recorder(ctx) || bar_active;
        if bar_active || help_active || exporting {
            // Leave pointer and viewport events (especially close/park) alone. Esc
            // dismissing a menu must not also park a draft or exit history.
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        Event::Key { .. }
                            | Event::Text(_)
                            | Event::Ime(_)
                            | Event::Copy
                            | Event::Cut
                            | Event::Paste(_)
                    )
                })
            });
        }
    }

    fn bar(&mut self, ui: &mut Ui, workspace: Option<&mut Workspace>) -> bool {
        let unlocked = workspace.is_some();
        let ready = workspace.as_deref().is_some_and(Workspace::can_start_action);
        let was_open = egui::menu::BarState::load(ui.ctx(), ui.id()).is_some();
        if !was_open && ui.input(|i| i.pointer.any_pressed()) {
            // Capture before the click on Edit takes focus from the field.
            self.field = ui
                .memory(|m| m.focused())
                .filter(|_| ui.rect_contains_pointer(ui.min_rect()))
                .filter(|&id| TextEdit::load_state(ui.ctx(), id).is_some());
        }
        ui.menu_button("File", |ui| {
            if ui
                .add_enabled(unlocked, Button::new("Export vault…"))
                .on_disabled_hover_text("Unlock the vault to export it.")
                .clicked()
            {
                self.export = Some(ExportDialog::default());
                ui.close_menu();
            }
            if ui.add_enabled(ready, Button::new("Merge from vault…")).clicked() {
                self.file_action = Some(FileAction::Merge);
                ui.close_menu();
            }
            if ui.add_enabled(ready, Button::new("Sync settings…").shortcut_text(",")).clicked() {
                self.file_action = Some(FileAction::SyncSettings);
                ui.close_menu();
            }
            if workspace.as_deref().is_some_and(Workspace::mirror_enabled) && ui.add_enabled(ready, Button::new("Review sync mirror…")).clicked() {
                self.file_action = Some(FileAction::ReviewMirror);
                ui.close_menu();
            }
            if ui.add_enabled(ready, Button::new("Recover deleted snippet…").shortcut_text("Shift+R")).clicked() {
                self.file_action = Some(FileAction::RecoverSnippet);
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Exit").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                ui.close_menu();
            }
        });
        ui.menu_button("Edit", |ui| {
            self.clipboard(ui);
            if let Some(app) = workspace {
                ui.separator();
                ui.add_enabled_ui(ready, |ui| {
                    for (label, shortcut, redo, enabled) in [
                        ("Undo vault change", "U", false, app.vault().can_undo()),
                        ("Redo vault change", "Ctrl+R", true, app.vault().can_redo()),
                    ] {
                        if ui.add_enabled(enabled, Button::new(label).shortcut_text(shortcut)).clicked() {
                            app.apply_session_edit(redo);
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    app.bulk_menu(ui);
                });
            }
        });
        ui.menu_button("View", |ui| {
            super::theme::picker(ui, &mut self.scheme);
            #[cfg(windows)]
            { ui.separator(); self.tray.menu(ui); }
        });
        ui.menu_button("Help", |ui| {
            for (page, label) in [
                (Help::Shortcuts, "Shortcuts"),
                (Help::Templates, "Snippet templates"),
                (Help::About, "About Snepit"),
            ] {
                if ui.button(label).clicked() {
                    self.help = Some(page);
                    ui.close_menu();
                }
            }
        });
        was_open || egui::menu::BarState::load(ui.ctx(), ui.id()).is_some()
    }

    fn clipboard(&mut self, ui: &mut Ui) {
        let selected = self
            .field
            .and_then(|id| TextEdit::load_state(ui.ctx(), id))
            .and_then(|s| s.cursor.char_range())
            .is_some_and(|r| r.primary.index != r.secondary.index);
        for (enabled, label, command) in [
            (selected, "Copy", ViewportCommand::RequestCopy),
            (self.field.is_some(), "Paste", ViewportCommand::RequestPaste),
        ] {
            if ui.add_enabled(enabled, Button::new(label)).clicked()
                && let Some(id) = self.field
            {
                // Let the original text widget handle the native event. This
                // retains selection, password-copy protection and paste validation.
                self.clipboard_focus = Some(id);
                ui.ctx().send_viewport_cmd(command);
                ui.close_menu();
            }
        }
    }
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;

/// A menu may take shortcuts from its own buttons, not from a focused field in another panel.
pub fn menu_owns_keys(ui: &Ui) -> bool {
    ui.memory(|m| m.focused()).is_none_or(|id| {
        ui.ctx().read_response(id).is_some_and(|r| r.layer_id == ui.layer_id())
    })
}

/// Context-menu shortcuts act on the row that owns the open menu.
pub fn command(ui: &mut Ui, label: &str, modifiers: egui::Modifiers, key: egui::Key) -> bool {
    let activated = ui.button(label).clicked()
        || (ui.is_enabled()
            && menu_owns_keys(ui)
            && ui.input_mut(|i| i.modifiers == modifiers && i.consume_key(modifiers, key)));
    if activated {
        ui.close_menu();
    }
    activated
}

fn shortcuts(ui: &mut Ui) {
    ui.heading("Keyboard shortcuts");
    ui.strong("Workspace");
    ui.label("←/h, →/l — Focus the adjacent pane · Tab / Shift+Tab — Cycle panes\n↑/k, ↓/j — Move within the focused pane · gg / Shift+G — First / last\n/ — Search the focused pane · Enter — Apply sidebar filter or edit snippet\na — Capture (add a child when a project row is highlighted)\ne — Edit highlighted context, project or snippet\nAlt+P — New project under current project (root in All projects)\ny — Copy snippet (fill, preview & save if it has inputs) · r — Confirm archive / unarchive snippet\nShift+H — Focus revision history");
    #[cfg(windows)]
    ui.label("Shift+T — Type the resolved snippet in the previous window. Enter confirms; the global shortcut stops typing.");
    ui.label("Right-click a context to edit its name and required tags, or choose New context. Esc cancels context edits.");
    ui.label("w — Focus projects. Right-click a project for actions: n notes, v preview, m move, r archive / unarchive, Shift+D delete. Deletion includes subprojects and snippets. Right-click All projects → Recover deleted project (Shift+R) to restore them.");
    ui.label("Edit → Undo vault change (u) / Redo vault change (Ctrl+R) — append a revision that reverses or reapplies a saved edit from this session.");
    ui.label("Edit → Bulk actions (Snippets pane): b toggles one mark, Ctrl+A marks all matches, m moves marked snippets, Shift+D deletes marked snippets after confirmation, and Esc clears marks.");
    ui.label("Snippets: Shift+D deletes the selected snippet, or the marked set. Shift+R or File → Recover deleted snippet lists deleted snippets from all projects. Enter selects one; Y confirms recovery.");
    ui.label("Shift+X — Discard a parked draft. For discard or project deletion: Y confirms, N or Esc cancels.");
    ui.strong("History");
    ui.label("↑/k, ↓/j — Select revision\ngg / Shift+G — First / last revision\n/ — Find revision\nEnter or v — Preview · x — Compare\nShift+R — Restore with confirmation\nh or Esc — Leave history");
    ui.strong("Editing");
    ui.label("Tab / Shift+Tab — Next / previous field\nCtrl+C / Ctrl+V — Copy / paste\nCtrl+S — Save\nEsc — Return and park changes");
}
