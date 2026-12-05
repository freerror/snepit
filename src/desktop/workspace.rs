use super::{editor::{Action, Editor}, rows};
use anyhow::{Result, ensure};
use eframe::egui::{self, Key};
use snepit::{PreparedHistory, Revision, Vault, model::{Draft, Id, Project, Snippet, parse_tags}, query::{Filter, Sort, fuzzy}};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::{self, JoinHandle}, time::Duration};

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
    history_job: Option<JoinHandle<Result<PreparedHistory>>>,
    cancel_history: Arc<AtomicBool>,
    history: Option<(Id, Vec<Revision>)>,
    history_query: String,
    preview: Option<(Id, String, String)>,
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.cancel_history.store(true, Ordering::Relaxed);
        if let Some(worker) = self.history_job.take() { let _ = worker.join(); }
    }
}

impl Workspace {
    pub fn new(vault: Vault) -> Self {
        Self { vault, filter: Filter::default(), projects: String::new(), tags: String::new(), selected: None,
            sidebar_project: false, editor: None, discard: false, message: String::new(), history_job: None,
            cancel_history: Arc::default(), history: None, history_query: String::new(), preview: None }
    }

    fn edit(&mut self, doc: Draft, new: bool) {
        if self.vault.collection().draft.is_some() { self.message = "Resume or discard the parked draft first.".into(); return; }
        self.editor = Some(Editor::new(doc, new));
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
        self.edit(doc, true);
    }

    fn finish(&mut self, action: Action) -> Result<()> {
        let Some(editor) = &self.editor else { return Ok(()) };
        match action {
            Action::Save => {
                let doc = editor.updated();
                let mut selected = None;
                self.vault.update(|c| { selected = c.apply_draft(doc)?; Ok(()) })?;
                if selected.is_some() { self.selected = selected; self.sidebar_project = false; }
                self.history = None;
                self.preview = None;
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

    fn load_history(&mut self, id: Id) -> Result<()> {
        self.preview = None;
        self.history = None;
        if let Some(rows) = self.vault.cached_history(id)? {
            self.history = Some((id, rows));
        } else if self.history_job.is_none() && let Some(job) = self.vault.history_job() {
            let cancel = Arc::clone(&self.cancel_history);
            self.history_job = Some(thread::Builder::new().name("snepit-history".into())
                .spawn(move || job.run(|| cancel.load(Ordering::Relaxed)))?);
        }
        Ok(())
    }

    fn poll_history(&mut self, ctx: &egui::Context) -> Result<()> {
        if self.history_job.as_ref().is_some_and(|job| job.is_finished()) {
            let job = self.history_job.take().unwrap();
            self.vault.accept_history(job.join().map_err(|_| anyhow::anyhow!("History worker stopped"))??);
            if let Some(id) = self.selected { self.load_history(id)?; }
        }
        if self.history_job.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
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
        if let Err(e) = self.poll_history(ctx) { self.message = format!("{e:#}"); }
        if self.vault.collection().draft.is_some() {
            egui::TopBottomPanel::top("draft").show(ctx, |ui| { ui.horizontal(|ui| {
                ui.label("Parked editor draft");
                if ui.button("Resume").clicked() { self.editor = self.vault.collection().draft.clone().map(|d| Editor::new(d, false)); self.discard = false; }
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
                self.edit(Draft::Project(Some(id), self.vault.collection().projects[&id].clone()), false);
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
        if !ctx.wants_keyboard_input() && self.editor.is_none() {
            let key = |k| ctx.input(|i| i.modifiers.is_none() && i.key_pressed(k));
            if key(Key::A) { self.create(self.sidebar_project && self.filter.project.is_some()); }
            if let Some(id) = self.selected {
                let index = ids.iter().position(|&x| x == id).unwrap();
                if key(Key::J) || key(Key::ArrowDown) { self.selected = ids.get(index + 1).copied().or(Some(id)); self.sidebar_project = false; }
                if key(Key::K) || key(Key::ArrowUp) { self.selected = Some(ids[index.saturating_sub(1)]); self.sidebar_project = false; }
                if key(Key::E) || key(Key::Enter) { self.edit(Draft::Snippet(Some(id), self.vault.collection().snippets[&id].clone()), false); }
                if key(Key::Y) { ctx.copy_text(self.vault.collection().snippets[&id].body.clone()); }
            }
        }
        egui::SidePanel::right("properties").default_width(300.0).show(ctx, |ui| {
            ui.heading("Properties");
            let Some(id) = self.selected else { ui.weak("Select a snippet."); return };
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Err(e) = self.properties(ui, id) { self.message = format!("{e:#}"); }
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| { ui.heading(format!("Snippets ({})", ids.len())); if ui.button("+ Capture").clicked() { self.create(false); } });
            if ids.is_empty() { ui.weak("No matching snippets. Capture one or change the filters."); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for id in ids {
                    let item = &self.vault.collection().snippets[&id];
                    let preview: String = item.body.lines().next().unwrap_or("").chars().take(90).collect();
                    let language = super::code::language(&item.title, item.tags.iter().map(String::as_str));
                    let preview = super::code::layout(ui, &preview, language);
                    if rows::row(ui, self.selected == Some(id), &item.title, Some(preview)).clicked() {
                        self.selected = Some(id);
                        self.sidebar_project = false;
                    }
                    ui.separator();
                }
            });
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui, id: Id) -> Result<()> {
        let c = self.vault.collection();
        let item = &c.snippets[&id];
        ui.strong(&item.title);
        ui.label(item.project.map(|p| c.project_path(p)).unwrap_or_else(|| "Unfiled".into()));
        ui.label(format!("{} · {}", item.status.label(), item.tags.iter().cloned().collect::<Vec<_>>().join(", ")));
        if !item.notes.is_empty() { ui.label(&item.notes); }
        if ui.button("Copy content (y)").clicked() { ui.ctx().copy_text(item.body.clone()); }
        if ui.button("Edit (e)").clicked() { self.edit(Draft::Snippet(Some(id), item.clone()), false); }
        let archived = self.vault.collection().snippets[&id].archived;
        if ui.button(if archived { "Restore from archive" } else { "Archive" }).clicked() {
            self.vault.update(|c| {
                ensure!(!matches!(c.draft, Some(Draft::Snippet(Some(target), _)) if target == id), "Resume the affected draft first");
                c.snippets.get_mut(&id).unwrap().archived = !archived;
                Ok(())
            })?;
            self.history = None;
        }
        ui.separator();
        ui.heading("History");
        if self.history_job.is_some() { ui.spinner(); }
        else if ui.button("Show revisions").clicked() { self.load_history(id)?; }
        if let Some((target, revisions)) = &self.history && *target == id {
            ui.add(egui::TextEdit::singleline(&mut self.history_query).hint_text("Find action or hash"));
            for rev in revisions {
                let hash = rev.hash();
                let label = format!("{} · {}", rev.action, &hash[..8]);
                let selected = self.preview.as_ref().is_some_and(|(target, version, _)| *target == id && *version == hash);
                if fuzzy(&self.history_query, &label) && rows::row(ui, selected, &label, None).clicked() {
                    self.preview = Some((id, hash, self.vault.version(rev)?.body));
                }
            }
            if let Some((target, hash, body)) = &self.preview && *target == id {
                ui.strong(format!("Version {}", &hash[..8]));
                ui.monospace(body);
                if ui.button("Copy version").clicked() { ui.ctx().copy_text(body.clone()); }
            }
        }
        Ok(())
    }
}
