use super::*;
use crate::confirm::Prompt;
use anyhow::Context as _;
use snepit::{
    model::{Collection, ItemTarget},
    query::move_destinations,
};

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
    Pick(Picker<Choice>),
}

#[derive(Clone, Copy)]
pub(super) enum Change {
    Recover(Id),
    Archive(Id, bool),
}

impl Change {
    pub(super) fn prompt(&self, vault: &Vault) -> Prompt {
        let data = vault.collection();
        match *self {
            Self::Recover(id) => Prompt::new(
                "Recover project?",
                vault
                    .deleted_projects()
                    .find(|(key, _)| *key == id)
                    .map(|(_, path)| path.to_owned())
                    .unwrap_or_default(),
                "Restore this project and its contents from encrypted history to their original location.",
                "Recover project [Y]",
            ),
            Self::Archive(id, archived) => Prompt::new(
                if archived {
                    "Archive project?"
                } else {
                    "Unarchive project?"
                },
                data.project_path(id),
                "Only this project's archive flag changes. Its path and contents stay the same.",
                if archived {
                    "Archive project [Y]"
                } else {
                    "Unarchive project [Y]"
                },
            ),
        }
    }

    pub(super) fn apply(self, app: &mut Workspace) -> Result<()> {
        match self {
            Self::Recover(id) => {
                let restored = app.vault.recover_project(id)?;
                app.show_recovered_project(id, restored);
            }
            Self::Archive(id, archived) => {
                app.vault.update(|c| {
                    c.projects
                        .get_mut(&id)
                        .context("Project is missing")?
                        .archived = archived;
                    Ok(())
                })?;
                app.project_changed(if archived {
                    "Project archived."
                } else {
                    "Project returned to the active view."
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Move { source: Id, parent: Option<Id> },
    Recover(Id),
}

pub(super) struct Picker<T> {
    heading: String,
    choices: Vec<(T, String)>,
    focus_search: bool,
    search: String,
    cursor: usize,
    pending_g: bool,
}

impl Picker<Choice> {
    fn move_project(data: &Collection, source: Id, sort: Sort) -> Self {
        let choices = move_destinations(data, ItemTarget::Project(source), sort)
            .map(|(parent, name)| (Choice::Move { source, parent }, name))
            .collect();
        Self::new("Move to an active project", choices)
    }

    fn recover(vault: &Vault) -> Self {
        let choices = vault
            .deleted_projects()
            .map(|(id, path)| (Choice::Recover(id), format!("{path} (#{id})")))
            .collect();
        Self::new("Recover a deleted project", choices)
    }
}

impl<T: Copy> Picker<T> {
    pub(super) fn new(heading: impl Into<String>, choices: Vec<(T, String)>) -> Self {
        Self {
            heading: heading.into(),
            focus_search: false,
            choices,
            search: String::new(),
            cursor: 0,
            pending_g: false,
        }
    }

    pub(super) fn focus_search(&mut self) {
        self.focus_search = true;
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> Option<T> {
        ui.heading(&self.heading);
        let field = ui.make_persistent_id("destination search");
        let focused = ui.memory(|m| m.focused());
        // Accept the highlighted result while typing; let Tab-focused buttons keep Enter.
        let enter = (focused.is_none() || focused == Some(field))
            && pressed(ui.ctx(), Modifiers::NONE, Key::Enter);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .id(field)
                .hint_text("Search…"),
        );
        if std::mem::take(&mut self.focus_search) {
            search.request_focus();
        }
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
                "Nothing to choose from."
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
        } else if pressed(ui.ctx(), Modifiers::NONE, Key::ArrowDown) {
            self.cursor = (self.cursor + 1).min(last);
        } else if pressed(ui.ctx(), Modifiers::NONE, Key::ArrowUp) {
            self.cursor = self.cursor.saturating_sub(1);
        }
        if enter {
            return Some(rows[self.cursor].0);
        }
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 40.0)
            .show(ui, |ui| {
                for (i, (choice, name)) in rows.into_iter().enumerate() {
                    let row = ui.selectable_label(i == self.cursor, name);
                    if self.cursor == i && before != i {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        return Some(*choice);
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
                    None,
                ));
                if matches!(action, Notes(_))
                    && let Some(editor) = &mut self.editor
                {
                    editor.focus_notes();
                }
                return;
            }
            Preview(id) => ProjectDialog::Preview(id),
            Delete(id) => {
                self.confirmation = Some(VaultAction::DeleteProject(id));
                return;
            }
            Archive(id) => {
                let archived = self.vault.collection().projects[&id].archived;
                self.confirmation = Some(VaultAction::Project(Change::Archive(id, !archived)));
                return;
            }
            Move(id) => ProjectDialog::Pick(Picker::move_project(
                self.vault.collection(),
                id,
                self.filter.sort,
            )),
            Recover => ProjectDialog::Pick(Picker::recover(&self.vault)),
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
                    ProjectDialog::Pick(mut picker) => match picker.show(ui) {
                        Some(Choice::Move { source, parent }) => {
                            self.vault
                                .update(|c| c.move_item(ItemTarget::Project(source), parent))?;
                            self.project_changed("Project moved.");
                            Ok(None)
                        }
                        Some(Choice::Recover(id)) => {
                            self.confirmation = Some(VaultAction::Project(Change::Recover(id)));
                            ui.ctx().request_repaint();
                            Ok(None)
                        }
                        None => Ok((!ui.button("Cancel [Esc]").clicked())
                            .then_some(ProjectDialog::Pick(picker))),
                    },
                }
            })
            .inner;
        match result {
            Ok(next) => self.project_dialog = next,
            Err(e) => self.message = format!("{e:#}"),
        }
    }

    fn show_recovered_project(&mut self, id: Id, restored: snepit::RecoveredSnippets) {
        let snepit::RecoveredSnippets { active, archived } = restored;
        let project_archived = self.vault.collection().projects[&id].archived;
        let show_archive = if active == 0 && archived == 0 {
            project_archived
        } else {
            archived > 0 && (active == 0 || project_archived)
        };
        self.filter = Filter {
            project: Some(id),
            archived: show_archive,
            sort: self.filter.sort,
            ..Default::default()
        };
        self.projects.clear();
        self.tags.clear();
        self.selected = self
            .browser
            .snippets(&self.vault, &self.filter)
            .first()
            .copied();
        self.pane = Pane::Snippets;
        self.scroll_cursor = true;
        // An archived root can contain active snippets. If only the active view has
        // rows, keep the recovered snippet selected when scope falls back to All projects.
        self.project_changed(&format!(
            "Project recovered: {active} active and {archived} archived snippets."
        ));
        self.nav = Nav::Project(self.filter.project);
    }

    pub(super) fn project_changed(&mut self, message: &str) {
        self.sync_project_scope();
        self.history.invalidate();
        self.message = message.into();
    }
}
