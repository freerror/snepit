use super::{editor::{Action, Editor}, history::History, rows};
use anyhow::{Result, ensure};
use eframe::egui::{self, Key};
use snepit::{template::CopyMode, Vault, model::{Draft, Id, Project, Snippet, parse_tags}, query::{Filter, Sort}};

pub struct Workspace {
    vault: Vault,
    filter: Filter,
    projects: String,
    tags: String,
    selected: Option<Id>,
    sidebar_project: bool,
    editor: Option<Editor>,
    discard: bool,
    message: String,
    history: History,
}

impl Workspace {
    pub fn new(vault: Vault) -> Self {
        Self { vault, filter: Filter::default(), projects: String::new(), tags: String::new(), selected: None,
            sidebar_project: false, editor: None, discard: false, message: String::new(), history: History::default() }
    }

    pub fn vault(&self) -> &Vault { &self.vault }

    fn edit(&mut self, doc: Draft) {
        if self.vault.collection().draft.is_some() { self.message = "Resume or discard the parked draft first.".into(); return; }
        self.editor = Some(Editor::new(doc));
        self.message.clear();
    }

    fn create(&mut self, project: bool) {
        let data = self.vault.collection();
        let parent = self.filter.project;
        if let Err(e) = data.check_active_destination(parent) { self.message = e.to_string(); return; }
        let doc = if project {
            Draft::Project(None, Project { parent, ..Default::default() })
        } else {
            let mut tags = self.filter.tags.clone();
            if let Some(c) = self.filter.context.and_then(|i| data.contexts.get(i)) { tags.extend(c.tags.iter().cloned()); }
            Draft::Snippet(None, Snippet { project: parent, tags, ..Default::default() })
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


    pub fn show(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("notice").show(ctx, |ui| {
            ui.label(if self.message.is_empty() { "Local encrypted vault" } else { &self.message });
        });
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
                if ui.button("Resume").clicked() { self.editor = self.vault.collection().draft.clone().map(Editor::new); self.discard = false; }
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
        egui::SidePanel::left("navigation").default_width(205.0).show(ctx, |ui| {
            ui.heading("Contexts");
            if rows::value(ui, &mut self.filter.context, None, "All contexts").clicked() { self.sidebar_project = false; }
            for (i, c) in self.vault.collection().contexts.iter().enumerate() {
                if rows::value(ui, &mut self.filter.context, Some(i), &c.name).clicked() { self.sidebar_project = false; }
            }
            ui.separator();
            ui.heading("Projects");
            ui.add(egui::TextEdit::singleline(&mut self.projects).hint_text("Find project"));
            if rows::value(ui, &mut self.filter.project, None, "All projects").clicked() { self.sidebar_project = false; }
            if ui.button("+ Project here").clicked() { self.create(true); }
            if let Some(id) = self.filter.project && ui.button("Edit project").clicked() {
                self.edit(Draft::Project(Some(id), self.vault.collection().projects[&id].clone()));
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                let data = self.vault.collection();
                for id in self.filter.projects(data, &self.projects) {
                    if rows::value(ui, &mut self.filter.project, Some(id), &data.project_path(id)).clicked() { self.sidebar_project = true; }
                }
            });
        });
        egui::TopBottomPanel::top("search").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.filter.title).hint_text("Find title").desired_width(145.0));
                ui.add(egui::TextEdit::singleline(&mut self.filter.content).hint_text("Find content").desired_width(145.0));
                if ui.add(egui::TextEdit::singleline(&mut self.tags).hint_text("Filter tags (a, b)").desired_width(125.0)).changed() { self.filter.tags = parse_tags(&self.tags); }
                if ui.checkbox(&mut self.filter.archived, "Archived").changed() {
                    self.filter.project = None;
                    self.sidebar_project = false;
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
        self.shortcuts(ctx, &ids);
        egui::SidePanel::right("properties").default_width(300.0).show(ctx, |ui| self.properties_panel(ui));
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| { ui.heading(format!("Snippets ({})", ids.len())); if ui.button("+ Capture").clicked() { self.create(false); } });
            if ids.is_empty() { ui.weak("No matching snippets. Capture one or change the filters."); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for id in ids {
                    let item = &self.vault.collection().snippets[&id];
                    let preview: String = item.body.lines().next().unwrap_or("").chars().take(90).collect();
                    let language = super::code::snippet_language(item);
                    let preview = super::code::layout(ui, &preview, language);
                    let row = rows::row(ui, self.selected == Some(id), &item.title, Some(preview));
                    if row.clicked() {
                        row.surrender_focus();
                        self.selected = Some(id);
                        self.sidebar_project = false;
                        self.history.focused = false;
                        ui.ctx().request_repaint();
                    }
                    ui.separator();
                }
            });
        });
        match self.history.show_dialog(ctx, &mut self.vault) {
            Ok(true) => self.message = "Restored content as a new revision.".into(),
            Err(e) => self.message = format!("{e:#}"),
            Ok(false) => {}
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, ids: &[Id]) {
        if self.selected.is_none() { self.history.focused = false; }
        if ctx.wants_keyboard_input() || self.editor.is_some() || self.history.modal_open() { return; }
        if self.selected.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, Key::H)) { self.history.focused = true; }
        let key = |k| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(k));
        if self.history.focused {
            if key(Key::H) || key(Key::Escape) || key(Key::ArrowLeft) { self.history.focused = false; }
            return;
        }
        if key(Key::A) { self.create(self.sidebar_project && self.filter.project.is_some()); }
        if let Some(id) = self.selected {
            let index = ids.iter().position(|&x| x == id).unwrap();
            if key(Key::J) || key(Key::ArrowDown) { self.selected = ids.get(index + 1).copied().or(Some(id)); self.sidebar_project = false; }
            if key(Key::K) || key(Key::ArrowUp) { self.selected = Some(ids[index.saturating_sub(1)]); self.sidebar_project = false; }
            if key(Key::E) || key(Key::Enter) { self.edit(Draft::Snippet(Some(id), self.vault.collection().snippets[&id].clone())); }
            if key(Key::Y) && let Err(e) = self.copy_snippet(ctx, id) { self.message = e.to_string(); }
        }
    }

    fn copy_snippet(&self, ctx: &egui::Context, id: Id) -> Result<()> {
        let data = self.vault.collection();
        let item = &data.snippets[&id];
        ctx.copy_text(CopyMode::for_snippet(id, item).render(data, &item.body)?);
        Ok(())
    }

    fn properties_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Properties");
        let Some(id) = self.selected else { ui.weak("Select a snippet."); return };
        egui::ScrollArea::vertical().id_salt("metadata").max_height(ui.available_height() * 0.4).show(ui, |ui| {
            if let Err(e) = self.properties(ui, id) { self.message = format!("{e:#}"); }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("revisions").show(ui, |ui| {
            if let Err(e) = self.history.panel(ui, &self.vault, id) { self.message = format!("{e:#}"); }
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui, id: Id) -> Result<()> {
        let c = self.vault.collection();
        let item = &c.snippets[&id];
        ui.strong(&item.title);
        ui.label(format!("Snippet ID: {id}"));
        ui.label(item.project.map(|p| c.project_path(p)).unwrap_or_else(|| "Unfiled".into()));
        ui.label(format!("{} · {}", item.status.label(), item.tags.iter().cloned().collect::<Vec<_>>().join(", ")));
        if !item.notes.is_empty() { ui.label(&item.notes); }
        if ui.button("Copy content (y)").clicked() { self.copy_snippet(ui.ctx(), id)?; }
        if ui.button("Edit (e)").clicked() { self.edit(Draft::Snippet(Some(id), item.clone())); }
        let archived = self.vault.collection().snippets[&id].archived;
        if ui.button(if archived { "Restore from archive" } else { "Archive" }).clicked() {
            self.vault.update(|c| {
                ensure!(!matches!(c.draft, Some(Draft::Snippet(Some(target), _)) if target == id), "Resume the affected draft first");
                c.snippets.get_mut(&id).unwrap().archived = !archived;
                Ok(())
            })?;
            self.history.invalidate();
        }
        Ok(())
    }
}
