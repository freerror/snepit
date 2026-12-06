use super::*;
use anyhow::Context as _;

#[derive(Clone, Copy)]
pub(super) enum ProjectAction {
    Edit(Id),
    Notes(Id),
    Preview(Id),
    Move(Id),
    Archive(Id),
    Delete(Id),
    Recover,
}

impl ProjectAction {
    pub(super) fn for_row(id: Option<Id>) -> impl Iterator<Item = Self> {
        use ProjectAction::*;
        id.into_iter()
            .flat_map(|id| {
                [
                    Edit(id),
                    Notes(id),
                    Preview(id),
                    Move(id),
                    Archive(id),
                    Delete(id),
                ]
            })
            .chain([Recover])
    }

    pub(super) fn shortcut(self) -> (Modifiers, Key) {
        use ProjectAction::*;
        match self {
            Delete(_) => (Modifiers::SHIFT, Key::D),
            Recover => (Modifiers::SHIFT, Key::R),
            Edit(_) => (Modifiers::NONE, Key::E),
            Notes(_) => (Modifiers::NONE, Key::N),
            Preview(_) => (Modifiers::NONE, Key::V),
            Move(_) => (Modifiers::NONE, Key::M),
            Archive(_) => (Modifiers::NONE, Key::R),
        }
    }

    pub(super) fn label(self, vault: &Vault) -> &'static str {
        use ProjectAction::*;
        match self {
            Edit(_) => "Edit project [e]",
            Notes(_) => "Edit notes [n]",
            Preview(_) => "Preview project [v]",
            Move(_) => "Move project… [m]",
            Archive(id) if vault.collection().projects[&id].archived => "Unarchive project… [r]",
            Archive(_) => "Archive project… [r]",
            Delete(_) => "Delete project… [Shift+D]",
            Recover => "Recover deleted project… [Shift+R]",
        }
    }
}

pub(super) enum ProjectDialog {
    Preview(Id),
    Pick(Picker),
    Confirm(Change),
}

impl ProjectDialog {
    pub(super) fn archive(vault: &Vault, id: Id) -> Self {
        Self::Confirm(Change::Archive(
            id,
            !vault.collection().projects[&id].archived,
        ))
    }
}

pub(super) enum Change {
    Delete(Id),
    Recover(Id),
    Archive(Id, bool),
}

impl Change {
    fn prompt(&self, vault: &Vault) -> (&'static str, String, &'static str) {
        let data = vault.collection();
        match *self {
            Self::Delete(id) => (
                "Delete project?",
                data.project_path(id),
                "This removes the project, its subprojects and their snippets from the live vault. Recover them later from All projects.",
            ),
            Self::Recover(id) => (
                "Recover project?",
                vault
                    .deleted_projects()
                    .find(|(key, _)| *key == id)
                    .map(|(_, path)| path.to_owned())
                    .unwrap_or_default(),
                "Restore this project and its contents from encrypted history to their original location.",
            ),
            Self::Archive(id, archived) => (
                if archived {
                    "Archive project?"
                } else {
                    "Unarchive project?"
                },
                data.project_path(id),
                "Only this project's archive flag changes. Its path and contents stay the same.",
            ),
        }
    }

    fn apply(self, vault: &mut Vault) -> Result<&'static str> {
        match self {
            Self::Delete(id) => {
                vault.delete_project(id)?;
                Ok("Project deleted. Right-click All projects to recover it and its contents.")
            }
            Self::Recover(id) => {
                vault.recover_project(id)?;
                Ok("Project and its contents recovered from history.")
            }
            Self::Archive(id, archived) => {
                vault.update(|c| {
                    c.projects
                        .get_mut(&id)
                        .context("Project is missing")?
                        .archived = archived;
                    Ok(())
                })?;
                Ok(if archived {
                    "Project archived."
                } else {
                    "Project returned to the active view."
                })
            }
        }
    }
}

pub(super) struct Picker {
    // None: choose a deleted project. Some: choose a new parent for this live project.
    moving: Option<Id>,
    choices: Vec<(Option<Id>, String)>,
    search: String,
    cursor: usize,
    pending_g: bool,
}

impl Picker {
    fn new(app: &Workspace, moving: Option<Id>) -> Self {
        let data = app.vault.collection();
        let choices = if let Some(source) = moving {
            let active = Filter {
                sort: app.filter.sort,
                ..Default::default()
            };
            std::iter::once((None, "Root (no parent)".into()))
                .chain(
                    active
                        .projects(data, "")
                        .into_iter()
                        .filter(|&id| !data.within(Some(id), source))
                        .map(|id| (Some(id), data.project_path(id))),
                )
                .collect()
        } else {
            app.vault
                .deleted_projects()
                .map(|(id, path)| (Some(id), format!("{path} (#{id})")))
                .collect()
        };
        Self {
            moving,
            choices,
            search: String::new(),
            cursor: 0,
            pending_g: false,
        }
    }

    // The outer Option is selection; the inner None is a real destination (root).
    fn show(&mut self, ui: &mut egui::Ui) -> Option<Option<Id>> {
        ui.heading(if self.moving.is_some() {
            "Move to an active project"
        } else {
            "Recover a deleted project"
        });
        let search = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Find project"));
        if search.changed() {
            self.cursor = 0;
        }
        let rows: Vec<_> = self
            .choices
            .iter()
            .filter(|(_, name)| snepit::query::fuzzy(&self.search, name))
            .collect();
        let Some(last) = rows.len().checked_sub(1) else {
            ui.weak(if self.choices.is_empty() {
                "No deleted projects to recover."
            } else {
                "No matches."
            });
            return None;
        };
        self.cursor = self.cursor.min(last);
        let before = self.cursor;
        if !search.has_focus() {
            self.cursor = navigate(ui.ctx(), self.cursor, last, &mut self.pending_g);
            if pressed(ui.ctx(), Modifiers::NONE, Key::Slash) {
                search.request_focus();
            }
        }
        if pressed(ui.ctx(), Modifiers::NONE, Key::Enter) {
            return Some(rows[self.cursor].0);
        }
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 40.0)
            .show(ui, |ui| {
                for (i, (id, name)) in rows.into_iter().enumerate() {
                    let row = ui.selectable_label(i == self.cursor, name);
                    if self.cursor == i && before != i {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        return Some(*id);
                    }
                }
                None
            })
            .inner
    }
}

impl Workspace {
    pub(super) fn project_action(&mut self, action: ProjectAction) {
        use ProjectAction::*;
        self.project_dialog = Some(match action {
            Edit(id) | Notes(id) => {
                self.edit(Draft::Project(
                    Some(id),
                    self.vault.collection().projects[&id].clone(),
                ));
                if matches!(action, Notes(_))
                    && let Some(editor) = &mut self.editor
                {
                    editor.focus_notes();
                }
                return;
            }
            Preview(id) => ProjectDialog::Preview(id),
            Delete(id) => ProjectDialog::Confirm(Change::Delete(id)),
            Archive(id) => ProjectDialog::archive(&self.vault, id),
            Move(id) => ProjectDialog::Pick(Picker::new(self, Some(id))),
            Recover => ProjectDialog::Pick(Picker::new(self, None)),
        });
    }

    pub(super) fn show_project_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.project_dialog.take() else {
            return;
        };
        let result = egui::CentralPanel::default()
            .show(ctx, |ui| -> Result<Option<ProjectDialog>> {
                if pressed(ctx, Modifiers::NONE, Key::Escape) {
                    return Ok(None);
                }
                match dialog {
                    ProjectDialog::Preview(id) => {
                        let data = self.vault.collection();
                        ui.heading(data.project_path(id));
                        if ui.button("Close [Esc]").clicked() {
                            return Ok(None);
                        }
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.label(&data.projects[&id].notes);
                            ui.strong("Direct children");
                            for p in data.projects.values().filter(|p| p.parent == Some(id)) {
                                ui.label(format!(
                                    "/ {}{}",
                                    p.title,
                                    if p.archived { " [archived]" } else { "" }
                                ));
                            }
                            for s in data.snippets.values().filter(|s| s.project == Some(id)) {
                                ui.label(format!(
                                    "• {}{}",
                                    s.title,
                                    if s.archived { " [archived]" } else { "" }
                                ));
                            }
                        });
                        Ok(Some(dialog))
                    }
                    ProjectDialog::Pick(mut picker) => {
                        if let Some(choice) = picker.show(ui) {
                            if let Some(source) = picker.moving {
                                self.vault.update(|c| {
                                    c.check_active_destination(choice)?;
                                    c.projects
                                        .get_mut(&source)
                                        .context("Project is missing")?
                                        .parent = choice;
                                    Ok(())
                                })?;
                                self.project_changed("Project moved.");
                                return Ok(None);
                            } else if let Some(id) = choice {
                                return Ok(Some(ProjectDialog::Confirm(Change::Recover(id))));
                            }
                        }
                        Ok((!ui.button("Cancel [Esc]").clicked())
                            .then_some(ProjectDialog::Pick(picker)))
                    }
                    ProjectDialog::Confirm(change) => {
                        let (title, path, effect) = change.prompt(&self.vault);
                        ui.heading(title);
                        ui.strong(path);
                        ui.label(effect);
                        if ui.button("Cancel [Esc]").clicked()
                            || pressed(ctx, Modifiers::NONE, Key::N)
                        {
                            return Ok(None);
                        }
                        if ui.button("Confirm [y]").clicked()
                            || pressed(ctx, Modifiers::NONE, Key::Y)
                        {
                            let message = change.apply(&mut self.vault)?;
                            self.project_changed(message);
                            return Ok(None);
                        }
                        Ok(Some(ProjectDialog::Confirm(change)))
                    }
                }
            })
            .inner;
        match result {
            Ok(next) => self.project_dialog = next,
            Err(e) => self.message = format!("{e:#}"),
        }
    }

    fn project_changed(&mut self, message: &str) {
        self.sync_project_scope();
        self.history.invalidate();
        self.message = message.into();
    }
}
