use super::{editor::{Action, ContextEditor, Editor}, history::History, menu::command, rows};
use super::{fill::Output, navigation::{Nav, Pane, navigate, pressed}};
use std::rc::Rc;
use snepit::query::SnippetMarks;
mod batch;
mod confirmation;
mod merge;
mod sync_settings;
mod pane_keys;
mod pages;
mod projects;
mod recovery;
use confirmation::VaultAction;
use projects::{ProjectAction, ProjectDialog};
use anyhow::Result;
use eframe::egui::{self, Key, Modifiers};
use snepit::{template::RenderPlan, Vault, model::{Draft, Id, Project, Snippet, parse_tags}, query::{Browser, Filter, Sort}};

#[cfg(all(test, any(windows, target_os = "linux")))]
#[path = "workspace_tests.rs"]
mod tests;

pub struct Workspace {
    sync: Option<snepit::SyncSession>,
    sync_dialog: Option<sync_settings::Dialog>,
    vault: Vault,
    merge: Option<snepit::MergeReview>,
    filter: Filter,
    browser: Browser,
    snippet_pages: pages::Pages<Id>,
    project_pages: pages::Pages<(Id, String)>,
    projects: String,
    tags: String,
    selected: Option<Id>,
    marks: SnippetMarks,
    mark_scope: Option<Rc<[Id]>>,
    snippet_move: Option<batch::SnippetMove>,
    recovery: Option<recovery::RecoveryPicker>,
    pane: Pane,
    nav: Nav,
    pending_g: bool,
    scroll_cursor: bool,
    widget_had_focus: bool,
    focus_title: bool,
    editor: Option<Editor>,
    context_editor: Option<ContextEditor>,
    fill: Option<super::fill::Fill>,
    confirmation: Option<VaultAction>,
    project_dialog: Option<ProjectDialog>,
    pub(super) message: String,
    #[cfg(windows)]
    pub(super) type_request: Option<String>,
    history: History,
}

impl Workspace {
    pub fn new(vault: Vault) -> Self {
        let (sync, message) = match vault.start_sync() {
            Ok(sync) => (sync, String::new()), Err(e) => (None, format!("Sync disabled: {e:#}")),
        };
        Self { #[cfg(windows)] type_request: None, sync, sync_dialog: None, vault, merge: None, browser: Browser::default(), snippet_pages: Default::default(), project_pages: Default::default(), filter: Filter::default(), projects: String::new(), tags: String::new(), selected: None, marks: SnippetMarks::default(), mark_scope: None, snippet_move: None, recovery: None,
            pane: Pane::Snippets, nav: Nav::Context(None), pending_g: false, scroll_cursor: false, widget_had_focus: false, focus_title: false, editor: None, context_editor: None, fill: None, confirmation: None, project_dialog: None, message, history: History::default() }
    }

    pub fn vault(&self) -> &Vault { &self.vault }

    #[cfg(any(windows, test))]
    pub fn request_title_search(&mut self) { self.focus_title = true; }

    fn edit(&mut self, doc: Draft) {
        if self.vault.collection().draft.is_some() { self.message = "Resume or discard the parked draft first.".into(); return; }
        self.editor = Some(Editor::new(doc, self.vault.collection()));
        self.message.clear();
    }

    fn create(&mut self, project: bool, parent: Option<Id>) {
        if self.filter.archived { self.message = "Return to the active view before creating items.".into(); return; }
        let data = self.vault.collection();
        if let Err(e) = data.check_active_destination(parent) { self.message = e.to_string(); return; }
        let doc = if project {
            Draft::Project(None, Project { parent, ..Default::default() }, None)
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
            Action::ProjectArchive(id) => {
                self.project_action(ProjectAction::Archive(id));
                return Ok(());
            }
            Action::Save => {
                let doc = editor.updated();
                let mut selected = None;
                self.vault.update(|c| { selected = c.apply_draft(doc)?; Ok(()) })?;
                if selected.is_some() { self.selected = selected; self.pane = Pane::Snippets; }
                self.project_changed("Saved to encrypted history.");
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

    fn sidebar(&mut self, ui: &mut egui::Ui) -> (std::rc::Rc<[(Id, String)]>, bool) {
        self.focus_on_click(ui, Pane::Sidebar);
        ui.heading("Contexts");
        let mut menu_open = false;
        egui::ScrollArea::vertical().id_salt("contexts").max_height(ui.available_height() * 0.4).show(ui, |ui| {
            menu_open |= self.context_row(ui, None);
            for i in 0..self.vault.collection().contexts.len() {
                menu_open |= self.context_row(ui, Some(i));
            }
        });
        ui.separator();
        ui.heading("Projects");
        ui.add(egui::TextEdit::singleline(&mut self.projects).id("project search".into()).hint_text("Find project"));
        let projects = self.browser.projects(&self.vault, &self.filter, &self.projects);
        if let Nav::Project(Some(id)) = self.nav && !projects.iter().any(|p| p.0 == id) { self.nav = Nav::Project(None); }
        menu_open |= self.project_row(ui, None, "All projects");
        let reveal = match self.nav {
            Nav::Project(Some(id)) if self.scroll_cursor && self.pane == Pane::Sidebar => projects.iter().position(|p| p.0 == id),
            _ => None,
        };
        if reveal.is_some() { self.scroll_cursor = false; }
        let estimated_row_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let mut pages = std::mem::take(&mut self.project_pages);
        pages.show(ui, &projects, pages::Layout { reveal, estimated_row_height },  |ui, (id, path)| {
            menu_open |= ui.push_id(id, |ui| self.project_row(ui, Some(*id), path)).inner;
        });
        self.project_pages = pages;
        (projects, menu_open)
    }

    fn context_row(&mut self, ui: &mut egui::Ui, index: Option<usize>) -> bool {
        let contexts = &self.vault.collection().contexts;
        let name = index.map_or("All contexts", |i| contexts[i].name.as_str());
        let row = rows::value(ui, &mut self.filter.context, index, name)
            .on_hover_text("Right-click for context actions");
        self.sidebar_cursor(ui, &row, Nav::Context(index));
        row.context_menu(|ui| {
            if command(ui, "New context [a]", Modifiers::NONE, Key::A) {
                self.context_editor = Some(ContextEditor::new(None));
            }
            if let Some(i) = index && command(ui, "Edit context [e]", Modifiers::NONE, Key::E) {
                self.context_editor = Some(ContextEditor::new(Some((i, &self.vault.collection().contexts[i]))));
            }
        }).is_some()
    }

    // A secondary click targets this row without changing the active snippet filter.
    fn project_row(&mut self, ui: &mut egui::Ui, id: Option<Id>, title: &str) -> bool {
        let row = rows::value(ui, &mut self.filter.project, id, title)
            .on_hover_text("Right-click for project actions");
        self.sidebar_cursor(ui, &row, Nav::Project(id));
        row.context_menu(|ui| {
            let active = !self.filter.archived && self.vault.collection().check_active_destination(id).is_ok();
            let (label, mods, key) = if id.is_some() { ("New child project [a]", Modifiers::NONE, Key::A) } else { ("New project [Alt+P]", Modifiers::ALT, Key::P) };
            if ui.add_enabled_ui(active, |ui| command(ui, label, mods, key)).inner { self.create(true, id); }
            for action in ProjectAction::for_row(id) {
                let (mods, key) = action.shortcut();
                if command(ui, action.label(&self.vault), mods, key) {
                    self.project_action(action);
                }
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
        if self.sync.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            if self.can_start_action() { self.poll_mirror(); }
        }
        if !self.show_sync_settings(ctx) { self.workspace(ctx); }
        self.widget_had_focus = ctx.wants_keyboard_input();
    }

    fn workspace(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("notice").show(ctx, |ui| {
            ui.label(if self.message.is_empty() { "Local encrypted vault" } else { &self.message });
        });
        if self.show_merge(ctx) { return; }
        if self.project_dialog.is_some() {
            self.show_project_dialog(ctx);
            return;
        }
        if let Some(form) = &mut self.context_editor {
            if form.show(ctx, &mut self.vault) { self.context_editor = None; }
            return;
        }
        if self.show_fill(ctx) { return; }
        if let Some(editor) = &mut self.editor {
            let action = if self.confirmation.is_some() { editor.show_inactive(ctx); None } else { editor.show(ctx) };
            let closing = ctx.input(|i| i.viewport().close_requested());
            if let Some(action) = action.or_else(|| closing.then_some(Action::Park)) && let Err(e) = self.finish(action) {
                self.message = format!("{e:#}");
                if closing { ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose); }
            }
            if let Some(action) = self.confirmation.clone() { action.show(ctx, self); }
            return;
        }
        if self.vault.collection().draft.is_some() {
            egui::TopBottomPanel::top("draft").show(ctx, |ui| { ui.horizontal(|ui| {
                ui.label("Parked editor draft");
                if ui.button("Resume").clicked() { self.editor = self.vault.collection().draft.clone().map(|d| Editor::resume(d, self.vault.collection())); }
                if ui.button("Discard… [Shift+X]").clicked() { self.confirmation = Some(VaultAction::DiscardDraft); }
            }); });
        }
        let sidebar = egui::SidePanel::left("navigation").default_width(205.0).show(ctx, |ui| self.sidebar(ui));
        let (projects, sidebar_menu_open) = sidebar.inner;
        egui::TopBottomPanel::top("search").show(ctx, |ui| {
            self.focus_on_click(ui, Pane::Snippets);
            ui.horizontal_wrapped(|ui| {
                let title = ui.add(egui::TextEdit::singleline(&mut self.filter.title).id(egui::Id::new("title search")).hint_text("Find title").desired_width(145.0));
                if self.focus_title && self.snippet_move.is_none() && !self.confirmation_open() && !self.history.modal_open() {
                    self.pane = Pane::Snippets;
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
        let ids = self.browser.snippets(&self.vault, &self.filter);
        self.sync_marks(&ids);
        let reset_selection = !self.selected.is_some_and(|id| ids.contains(&id));
        if reset_selection { self.selected = ids.first().copied(); }
        let mut snippet_menu_open = false;
        let width = ctx.style().spacing.text_edit_width;
        let properties = egui::SidePanel::right("properties").default_width(width).max_width(width).show(ctx, |ui| self.properties_panel(ui));
        let snippets = egui::CentralPanel::default().show(ctx, |ui| {
            self.focus_on_click(ui, Pane::Snippets);
            ui.horizontal(|ui| { ui.heading(format!("Snippets ({})", ids.len())); if ui.button("+ Capture").clicked() { self.create(false, self.filter.project); } });
            if self.marks.count() > 0 { ui.weak(format!("{} marked · bulk actions in Edit", self.marks.count())); }
            if ids.is_empty() { ui.weak("No matching snippets. Capture one or change the filters."); }
            let reveal = if self.pane == Pane::Snippets && std::mem::take(&mut self.scroll_cursor) {
                self.selected.and_then(|id| ids.iter().position(|&row| row == id))
            } else {
                (reset_selection && !ids.is_empty()).then_some(0)
            };
            let mut pages = std::mem::take(&mut self.snippet_pages);
            let estimated_row_height = ui.spacing().interact_size.y * 3.0;
            pages.show(ui, &ids, pages::Layout { reveal, estimated_row_height }, |ui, &id| {
                ui.spacing_mut().item_spacing.y = 0.0;
                snippet_menu_open |= ui.push_id(id, |ui| self.snippet_row(ui, id)).inner;
                ui.add(egui::Separator::default().spacing(1.0));
            });
            self.snippet_pages = pages;
        });
        if self.context_editor.is_none() && !sidebar_menu_open && !snippet_menu_open { self.shortcuts(ctx, &ids, &projects); }
        // Paint after navigation so a click or shortcut moves the outline in this frame.
        let active = match self.pane {
            Pane::Sidebar => sidebar.response,
            Pane::Snippets => snippets.response,
            Pane::History => properties.response,
        };
        let stroke = egui::Stroke::new(2.0_f32, ctx.style().visuals.hyperlink_color);
        ctx.layer_painter(active.layer_id).rect_stroke(active.interact_rect, 0, stroke, egui::StrokeKind::Inside);
        if self.recovery.is_some() { self.show_recovery(ctx); return; }
        if self.snippet_move.is_some() { self.show_snippet_move(ctx); return; }
        if let Some(action) = self.confirmation.clone() { action.show(ctx, self); return; }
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
        let marked = self.marks.contains(id);
        let marked_title;
        let title = if marked { marked_title = format!("[x] {}", item.title); &marked_title } else { &item.title };
        let (row, copied) = rows::snippet(ui, self.selected == Some(id), title, preview, pressed);
        if copied { self.copy_snippet(ui.ctx(), id); }
        if row.clicked() {
            row.surrender_focus();
            if ui.input(|i| i.modifiers.ctrl) { self.marks.toggle(id); }
            self.selected = Some(id);
            self.pane = Pane::Snippets;
            ui.ctx().request_repaint();
        }
        row.context_menu(|ui| {
            if command(ui, if marked { "Unmark [b]" } else { "Mark [b]" }, Modifiers::NONE, Key::B) { self.marks.toggle(id); }
            let archive = if self.vault.collection().snippets[&id].archived { "Restore from archive [r]" } else { "Archive [r]" };
            if command(ui, "Copy content [y]", Modifiers::NONE, Key::Y) { self.copy_snippet(ui.ctx(), id); }
            if self.vault.collection().snippets[&id].expand_on_copy && ui.button("Fill, copy & save").clicked() { ui.close_menu(); self.resolve(ui.ctx(), id, Output::ReviewAndCopy); }
            #[cfg(windows)]
            if command(ui, "Type in previous window [Shift+T]", Modifiers::SHIFT, Key::T) { self.resolve(ui.ctx(), id, Output::Type); }
            if command(ui, "Move snippet… [m]", Modifiers::NONE, Key::M) { self.move_picker(vec![id]); }
            if command(ui, "Edit [e]", Modifiers::NONE, Key::E) { self.edit_snippet(id); }
            if command(ui, archive, Modifiers::NONE, Key::R) { self.request_archive(id); }
            if command(ui, "Delete snippet… [Shift+D]", Modifiers::SHIFT, Key::D) { self.confirmation = Some(VaultAction::DeleteSnippet(id)); }
        }).is_some()
    }

    fn snippet_keys(&mut self, ctx: &egui::Context, ids: &[Id]) {
        if self.batch_keys(ctx, ids) { return; }
        if pressed(ctx, Modifiers::SHIFT, Key::R) { self.open_recovery(); return; }
        let key = |k| pressed(ctx, Modifiers::NONE, k);
        if key(Key::A) { self.create(false, self.filter.project); return; }
        if let Some(id) = self.selected {
            let index = ids.iter().position(|&x| x == id).unwrap();
            let next = navigate(ctx, index, ids.len() - 1, &mut self.pending_g);
            if next != index { self.selected = Some(ids[next]); self.scroll_cursor = true; ctx.request_repaint(); }
            if key(Key::E) || key(Key::Enter) { self.edit_snippet(id); }
            if key(Key::Y) { self.copy_snippet(ctx, id); }
            #[cfg(windows)]
            if ctx.input_mut(|i| i.modifiers == Modifiers::SHIFT && i.consume_key(Modifiers::SHIFT, Key::T)) { self.resolve(ctx, id, Output::Type); }
            if key(Key::R) { self.request_archive(id); }
            if pressed(ctx, Modifiers::SHIFT, Key::D) { self.confirmation = Some(VaultAction::DeleteSnippet(id)); }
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
        self.focus_on_click(ui, Pane::History);
        ui.heading("Properties");
        let Some(id) = self.selected else { ui.weak("Select a snippet."); return };
        egui::ScrollArea::vertical().id_salt("metadata").max_height(ui.available_height() * 0.4).show(ui, |ui| {
            self.properties(ui, id);
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("revisions").show(ui, |ui| {
            if let Err(e) = self.history.panel(ui, &self.vault, id, self.pane == Pane::History && !self.confirmation_open()) { self.message = format!("{e:#}"); }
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

    pub(super) fn apply_session_edit(&mut self, redo: bool) {
        let result = if redo { self.vault.redo() } else { self.vault.undo() };
        if let Err(e) = result { self.message = format!("{e:#}"); return; }
        let count = self.vault.collection().contexts.len();
        self.filter.context = self.filter.context.filter(|&i| i < count);
        if matches!(self.nav, Nav::Context(Some(i)) if i >= count) { self.nav = Nav::Context(None); }
        self.project_changed(if redo { "Change redone as a new revision." } else { "Change undone as a new revision." });
    }

    pub fn can_start_action(&self) -> bool {
        self.sync_dialog.is_none() && self.merge.is_none() && self.editor.is_none() && self.context_editor.is_none()
            && self.fill.is_none() && self.project_dialog.is_none() && self.snippet_move.is_none()
            && !self.confirmation_open() && !self.history.modal_open()
    }

    fn confirmation_open(&self) -> bool { self.confirmation.is_some() || self.recovery.is_some() }

    fn sync_project_scope(&mut self) {
        self.filter.retain_visible_project(self.vault.collection());
    }

    fn request_archive(&mut self, id: Id) {
        self.confirmation = Some(VaultAction::ArchiveSnippet(id, !self.vault.collection().snippets[&id].archived));
        self.pane = Pane::Snippets;
    }
}
