use super::{editor::{Action, ContextEditor, Editor}, history::History, menu::command, rows};
use super::fill::Output;
use anyhow::{Result, ensure};
use eframe::egui::{self, Key, Modifiers};
use snepit::{template::RenderPlan, Vault, model::{Draft, Id, Project, Snippet, parse_tags}, query::{Filter, Sort}};

#[cfg(all(test, any(windows, target_os = "linux")))]
#[path = "workspace_tests.rs"]
mod tests;

pub struct Workspace {
    vault: Vault,
    filter: Filter,
    projects: String,
    tags: String,
    selected: Option<Id>,
    sidebar_project: bool,
    focus_title: bool,
    editor: Option<Editor>,
    context_editor: Option<ContextEditor>,
    fill: Option<super::fill::Fill>,
    discard: bool,
    pending_archive: Option<(Id, bool)>,
    pub(super) message: String,
    #[cfg(windows)]
    pub(super) type_request: Option<String>,
    history: History,
}

impl Workspace {
    pub fn new(vault: Vault) -> Self {
        Self { #[cfg(windows)] type_request: None, vault, filter: Filter::default(), projects: String::new(), tags: String::new(), selected: None,
            sidebar_project: false, focus_title: false, editor: None, context_editor: None, fill: None, discard: false, pending_archive: None, message: String::new(), history: History::default() }
    }

    pub fn vault(&self) -> &Vault { &self.vault }

    #[cfg(any(windows, test))]
    pub fn request_title_search(&mut self) { self.focus_title = true; }

    fn edit(&mut self, doc: Draft) {
        if self.vault.collection().draft.is_some() { self.message = "Resume or discard the parked draft first.".into(); return; }
        self.editor = Some(Editor::new(doc));
        self.message.clear();
    }

    fn create(&mut self, project: bool, parent: Option<Id>) {
        let data = self.vault.collection();
        if let Err(e) = data.check_active_destination(parent) { self.message = e.to_string(); return; }
        let doc = if project {
            Draft::Project(None, Project { parent, ..Default::default() })
        } else {
            let mut tags = self.filter.tags.clone();
            if let Some(c) = self.filter.context.and_then(|i| data.contexts.get(i)) { tags.extend(c.tags.iter().cloned()); }
            Draft::Snippet(None, Snippet { title: snepit::capture::default_title(), project: parent, tags, ..Default::default() })
        };
        self.edit(doc);
    }

    fn finish(&mut self, action: Action) -> Result<()> {
        let Some(editor) = &self.editor else { return Ok(()) };
        match action {
            Action::Save => {
                let doc = editor.updated();
                let mut selected = None;
                self.vault.update(|c| { selected = c.apply_draft(doc)?; Ok(()) })?;
                if selected.is_some() { self.selected = selected; self.sidebar_project = false; }
                self.history.invalidate();
                self.message = "Saved to encrypted history.".into();
            }
            Action::Park if editor.changed() => {
                let draft = editor.updated();
                self.vault.update(|c| { c.draft = Some(draft); Ok(()) })?;
                self.message = "Draft parked in the vault.".into();
            }
            Action::Park => self.message.clear(),
        }
        self.editor = None;
        Ok(())
    }

    fn context_row(&mut self, ui: &mut egui::Ui, index: Option<usize>) -> bool {
        let contexts = &self.vault.collection().contexts;
        let name = index.map_or("All contexts", |i| contexts[i].name.as_str());
        let row = rows::value(ui, &mut self.filter.context, index, name)
            .on_hover_text("Right-click for context actions");
        if row.clicked() { self.sidebar_project = false; }
        row.context_menu(|ui| {
            if command(ui, "New context [a]", Modifiers::NONE, Key::A) {
                self.context_editor = Some(ContextEditor::new(None));
            }
            if let Some(i) = index && command(ui, "Edit context [e]", Modifiers::NONE, Key::E) {
                self.context_editor = Some(ContextEditor::new(Some((i, &contexts[i]))));
            }
        }).is_some()
    }

    // A secondary click targets this row without changing the active snippet filter.
    fn project_row(&mut self, ui: &mut egui::Ui, id: Option<Id>, title: &str) -> bool {
        let row = rows::value(ui, &mut self.filter.project, id, title)
            .on_hover_text("Right-click for project actions");
        if row.clicked() { self.sidebar_project = id.is_some(); }
        row.context_menu(|ui| {
            let active = self.vault.collection().check_active_destination(id).is_ok();
            let (label, mods, key) = if id.is_some() { ("New child project [a]", Modifiers::NONE, Key::A) } else { ("New project [Alt+P]", Modifiers::ALT, Key::P) };
            if ui.add_enabled_ui(active, |ui| command(ui, label, mods, key)).inner { self.create(true, id); }
            if let Some(id) = id && command(ui, "Edit project [e]", Modifiers::NONE, Key::E) {
                self.edit(Draft::Project(Some(id), self.vault.collection().projects[&id].clone()));
            }
        }).is_some()
    }

    fn show_fill(&mut self, ctx: &egui::Context) -> bool {
        if let Some(fill) = &mut self.fill {
            match fill.show(ctx) {
                super::fill::Action::Stay => {},
                super::fill::Action::Cancel => { self.fill = None; self.message.clear(); },
                super::fill::Action::Confirm => match fill.save(&mut self.vault) {
                    Ok((id, body)) => {
                        let output = fill.output;
                        self.fill = None;
                        self.selected = Some(id);
                        self.history.invalidate();
                        self.message = "Saved and copied the rendered snippet.".into();
                        self.deliver(ctx, id, body, output);
                    },
                    Err(e) => self.message = format!("Not saved: {e:#}"),
                },
            }
            return true;
        }
        false
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("notice").show(ctx, |ui| {
            ui.label(if self.message.is_empty() { "Local encrypted vault" } else { &self.message });
        });
        if let Some(form) = &mut self.context_editor {
            if form.show(ctx, &mut self.vault) { self.context_editor = None; }
            return;
        }
        if self.show_fill(ctx) { return; }
        if let Some(editor) = &mut self.editor {
            let action = editor.show(ctx);
            let closing = ctx.input(|i| i.viewport().close_requested());
            if let Some(action) = action.or_else(|| closing.then_some(Action::Park)) && let Err(e) = self.finish(action) {
                self.message = format!("{e:#}");
                if closing { ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose); }
            }
            return;
        }
        if self.vault.collection().draft.is_some() {
            egui::TopBottomPanel::top("draft").show(ctx, |ui| { ui.horizontal(|ui| {
                ui.label("Parked editor draft");
                if ui.button("Resume").clicked() { self.editor = self.vault.collection().draft.clone().map(Editor::resume); self.discard = false; }
                if !self.discard { if ui.button("Discard…").clicked() { self.discard = true; } }
                else {
                    if ui.button("Confirm discard").clicked() {
                        if let Err(e) = self.vault.update(|c| { c.draft = None; Ok(()) }) { self.message = format!("{e:#}"); }
                        self.discard = false;
                    }
                    if ui.button("Keep").clicked() { self.discard = false; }
                }
            }); });
        }
        let mut sidebar_menu_open = false;
        egui::SidePanel::left("navigation").default_width(205.0).show(ctx, |ui| {
            ui.heading("Contexts");
            egui::ScrollArea::vertical().id_salt("contexts").max_height(ui.available_height() * 0.4).show(ui, |ui| {
                sidebar_menu_open |= self.context_row(ui, None);
                for i in 0..self.vault.collection().contexts.len() {
                    sidebar_menu_open |= self.context_row(ui, Some(i));
                }
            });
            ui.separator();
            ui.heading("Projects");
            ui.add(egui::TextEdit::singleline(&mut self.projects).hint_text("Find project"));
            sidebar_menu_open |= self.project_row(ui, None, "All projects");
            egui::ScrollArea::vertical().show(ui, |ui| {
                for id in self.filter.projects(self.vault.collection(), &self.projects) {
                    let path = self.vault.collection().project_path(id);
                    sidebar_menu_open |= ui.push_id(id, |ui| self.project_row(ui, Some(id), &path)).inner;
                }
            });
        });
        egui::TopBottomPanel::top("search").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let title = ui.add(egui::TextEdit::singleline(&mut self.filter.title).id(egui::Id::new("title search")).hint_text("Find title").desired_width(145.0));
                if self.focus_title && self.pending_archive.is_none() && !self.history.modal_open() {
                    self.history.focused = false;
                    title.request_focus();
                    self.focus_title = false;
                }
                ui.add(egui::TextEdit::singleline(&mut self.filter.content).hint_text("Find content").desired_width(145.0));
                if ui.add(egui::TextEdit::singleline(&mut self.tags).hint_text("Filter tags (a, b)").desired_width(125.0)).changed() { self.filter.tags = parse_tags(&self.tags); }
                if ui.checkbox(&mut self.filter.archived, "Archived").changed() {
                    self.sync_project_scope();
                }
                egui::ComboBox::from_label("Sort")
                    .selected_text(match self.filter.sort { Sort::Name => "Name", Sort::Recent => "Recent" })
                    .show_ui(ui, |ui| {
                        rows::value(ui, &mut self.filter.sort, Sort::Name, "Name");
                        rows::value(ui, &mut self.filter.sort, Sort::Recent, "Recent");
                    });
            });
        });
        let ids = self.filter.snippets(self.vault.collection());
        if !self.selected.is_some_and(|id| ids.contains(&id)) { self.selected = ids.first().copied(); }
        let mut snippet_menu_open = false;
        let width = ctx.style().spacing.text_edit_width;
        egui::SidePanel::right("properties").default_width(width).max_width(width).show(ctx, |ui| self.properties_panel(ui));
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| { ui.heading(format!("Snippets ({})", ids.len())); if ui.button("+ Capture").clicked() { self.create(false, self.filter.project); } });
            if ids.is_empty() { ui.weak("No matching snippets. Capture one or change the filters."); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for &id in &ids {
                    snippet_menu_open |= ui.push_id(id, |ui| self.snippet_row(ui, id)).inner;
                    ui.add(egui::Separator::default().spacing(1.0));
                }
            });
        });
        if self.context_editor.is_none() && !sidebar_menu_open && !snippet_menu_open { self.shortcuts(ctx, &ids); }
        if self.pending_archive.is_some() { self.archive_dialog(ctx); return; }
        match self.history.show_dialog(ctx, &mut self.vault) {
            Ok(true) => self.message = "Restored content as a new revision.".into(),
            Err(e) => self.message = format!("{e:#}"),
            Ok(false) => {}
        }
    }

    fn snippet_row(&mut self, ui: &mut egui::Ui, id: Id) -> bool {
        let item = &self.vault.collection().snippets[&id];
        let preview = super::code::preview(ui, item);
        let pressed = super::feedback::pressed(ui.ctx(), super::feedback::Target::Row(id));
        let (row, copied) = rows::snippet(ui, self.selected == Some(id), &item.title, preview, pressed);
        if copied { self.copy_snippet(ui.ctx(), id); }
        if row.clicked() {
            row.surrender_focus();
            self.selected = Some(id);
            self.sidebar_project = false;
            self.history.focused = false;
            ui.ctx().request_repaint();
        }
        row.context_menu(|ui| {
            let archive = if self.vault.collection().snippets[&id].archived { "Restore from archive [r]" } else { "Archive [r]" };
            if command(ui, "Copy content [y]", Modifiers::NONE, Key::Y) { self.copy_snippet(ui.ctx(), id); }
            if self.vault.collection().snippets[&id].expand_on_copy && ui.button("Fill, copy & save").clicked() { ui.close_menu(); self.resolve(ui.ctx(), id, Output::ReviewAndCopy); }
            #[cfg(windows)]
            if command(ui, "Type in previous window [Shift+T]", Modifiers::SHIFT, Key::T) { self.resolve(ui.ctx(), id, Output::Type); }
            if command(ui, "Edit [e]", Modifiers::NONE, Key::E) { self.edit_snippet(id); }
            if command(ui, archive, Modifiers::NONE, Key::R) { self.request_archive(id); }
        }).is_some()
    }

    fn shortcuts(&mut self, ctx: &egui::Context, ids: &[Id]) {
        if self.selected.is_none() { self.history.focused = false; }
        if ctx.wants_keyboard_input() || self.editor.is_some() || self.fill.is_some() || self.pending_archive.is_some() || self.history.modal_open() { return; }
        if self.selected.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::H)) { self.history.focused = true; }
        let key = |k| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(k));
        if self.history.focused {
            if key(Key::H) || key(Key::Escape) || key(Key::ArrowLeft) { self.history.focused = false; }
            return;
        }
        if ctx.input_mut(|i| i.modifiers == Modifiers::ALT && i.consume_key(Modifiers::ALT, Key::P)) { self.create(true, self.filter.project); return; }
        if self.sidebar_project && key(Key::E) && let Some(id) = self.filter.project {
            self.edit(Draft::Project(Some(id), self.vault.collection().projects[&id].clone()));
            return;
        }
        if key(Key::A) { self.create(self.sidebar_project && self.filter.project.is_some(), self.filter.project); }
        if let Some(id) = self.selected {
            let index = ids.iter().position(|&x| x == id).unwrap();
            if key(Key::J) || key(Key::ArrowDown) { self.selected = ids.get(index + 1).copied().or(Some(id)); self.sidebar_project = false; }
            if key(Key::K) || key(Key::ArrowUp) { self.selected = Some(ids[index.saturating_sub(1)]); self.sidebar_project = false; }
            if key(Key::E) || key(Key::Enter) { self.edit_snippet(id); }
            if key(Key::Y) { self.copy_snippet(ctx, id); }
            #[cfg(windows)]
            if ctx.input_mut(|i| i.modifiers == Modifiers::SHIFT && i.consume_key(Modifiers::SHIFT, Key::T)) { self.resolve(ctx, id, Output::Type); }
            if key(Key::R) { self.request_archive(id); }
        }
    }

    fn edit_snippet(&mut self, id: Id) {
        self.edit(Draft::Snippet(Some(id), self.vault.collection().snippets[&id].clone()));
    }

    fn copy_snippet(&mut self, ctx: &egui::Context, id: Id) {
        self.resolve(ctx, id, Output::Copy);
    }

    fn deliver(&mut self, ctx: &egui::Context, id: Id, text: String, output: Output) {
        match output {
            #[cfg(windows)]
            Output::Type => { self.type_request = Some(text); self.message.clear(); ctx.request_repaint(); }
            Output::Copy | Output::ReviewAndCopy => super::feedback::copy(ctx, text, super::feedback::Target::Row(id)),
        }
    }

    fn resolve(&mut self, ctx: &egui::Context, id: Id, output: Output) {
        let result = (|| -> Result<()> {
            let data = self.vault.collection();
            let item = &data.snippets[&id];
            let text = if item.expand_on_copy {
                let plan = RenderPlan::prepare(data, id, &item.body)?;
                if output == Output::ReviewAndCopy || !plan.inputs().is_empty() {
                    self.fill = Some(super::fill::Fill::new(data, id, plan, output)?);
                    self.message.clear();
                    return Ok(());
                }
                match output {
                    #[cfg(windows)]
                    Output::Type => plan.render_for_typing(&[])?,
                    _ => plan.render(&[])?,
                }
            } else { item.body.clone() };
            self.message = format!("Copied {}.", item.title);
            self.deliver(ctx, id, text, output);
            Ok(())
        })();
        if let Err(e) = result { self.message = e.to_string(); }
    }

    fn properties_panel(&mut self, ui: &mut egui::Ui) {
        // Keep the dragged width even when the empty-state label is the only content.
        ui.set_min_width(ui.available_width());
        ui.heading("Properties");
        let Some(id) = self.selected else { ui.weak("Select a snippet."); return };
        egui::ScrollArea::vertical().id_salt("metadata").max_height(ui.available_height() * 0.4).show(ui, |ui| {
            self.properties(ui, id);
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("revisions").show(ui, |ui| {
            if let Err(e) = self.history.panel(ui, &self.vault, id) { self.message = format!("{e:#}"); }
        });
    }

    fn properties(&self, ui: &mut egui::Ui, id: Id) {
        let c = self.vault.collection();
        let item = &c.snippets[&id];
        ui.strong(&item.title);
        ui.label(format!("Snippet ID: {id}"));
        ui.label(item.project.map(|p| c.project_path(p)).unwrap_or_else(|| "Unfiled".into()));
        ui.label(format!("{} · {}", item.status.label(), item.tags.iter().cloned().collect::<Vec<_>>().join(", ")));
        if !item.notes.is_empty() { ui.label(&item.notes); }
    }

    fn sync_project_scope(&mut self) {
        self.filter.retain_visible_project(self.vault.collection());
        if self.filter.project.is_none() { self.sidebar_project = false; }
    }

    fn request_archive(&mut self, id: Id) {
        self.pending_archive = Some((id, !self.vault.collection().snippets[&id].archived));
        self.history.focused = false;
    }

    fn archive_dialog(&mut self, ctx: &egui::Context) {
        let Some((id, archive)) = self.pending_archive else { return };
        let action = if archive { "archive" } else { "unarchive" };
        let response = egui::Modal::new("confirm snippet archive".into()).show(ctx, |ui| {
            ui.heading(if archive { "Archive snippet?" } else { "Unarchive snippet?" });
            ui.label(&self.vault.collection().snippets[&id].title);
            ui.weak("The snippet stays in its project.");
            ui.horizontal(|ui| {
                let yes = ui.button(format!("Confirm {action} [y]")).clicked() || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Y));
                let no = ui.button("Cancel [Esc]").clicked() || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::N));
                (yes, no)
            }).inner
        });
        let (yes, no) = response.inner;
        if no || response.should_close() { self.pending_archive = None; return; }
        if !yes { return; }
        self.pending_archive = None;
        match self.vault.update(|c| {
            ensure!(!matches!(c.draft, Some(Draft::Snippet(Some(target), _)) if target == id), "Resume the affected draft first");
            let item = c.snippets.get_mut(&id).unwrap();
            item.archived = archive;
            Ok(())
        }) {
            Ok(()) => { self.sync_project_scope(); self.history.invalidate(); },
            Err(e) => self.message = format!("{e:#}"),
        }
    }
}
