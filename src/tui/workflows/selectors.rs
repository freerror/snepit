use crate::tui::{
    App,
    app::{Nav, Pane},
    edit::Field,
    modal::{Confirm, Modal, Picker, PickerKind, PromptKind, Target, Value},
};
use anyhow::{Result, bail};
use crossterm::event::KeyCode as K;
use snepit::{
    model::{Status, parse_tags},
    query::move_destinations,
};

impl App {
    pub fn search(&mut self, kind: PromptKind) {
        let value = match kind {
            PromptKind::Projects => self.project_search.clone(),
            PromptKind::Titles => self.filter.title.clone(),
            PromptKind::Content => self.filter.content.clone(),
            PromptKind::Tags => self
                .filter
                .tags
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            PromptKind::History => self.right_search.clone(),
        };
        let mut field = Field::new(kind.label(), &value, false);
        field.text.move_cursor(ratatui_textarea::CursorMove::End);
        self.modal = Some(Modal::Prompt(kind, Box::new(field)));
    }

    pub fn apply_search(&mut self, kind: PromptKind, input: String) {
        match kind {
            PromptKind::Projects => self.project_search = input,
            PromptKind::Titles => self.filter.title = input,
            PromptKind::Content => self.filter.content = input,
            PromptKind::Tags => self.filter.tags = parse_tags(&input),
            PromptKind::History => {
                self.right_search = input;
                self.filter_history();
            }
        }
        self.notice = "Filter applied (Esc clears filters)".into();
        self.sync();
    }

    pub fn activate(&mut self, nav: Nav) {
        match nav {
            Nav::Context(value) => self.filter.context = value,
            Nav::Project(value) => {
                self.filter.project = value;
                self.focus = Pane::Middle;
            }
        }
        self.sync();
    }

    pub fn context_by_name(&mut self, name: &str) {
        match self
            .data()
            .contexts
            .iter()
            .position(|value| value.name.eq_ignore_ascii_case(name))
        {
            Some(index) => self.activate(Nav::Context(Some(index))),
            None => self.notice = format!("No {name} context (c opens contexts)"),
        }
    }

    pub fn context_picker(&mut self) {
        let choices = std::iter::once(("All contexts".into(), Value::Nav(Nav::Context(None))))
            .chain(
                self.data()
                    .contexts
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (c.name.clone(), Value::Nav(Nav::Context(Some(i))))),
            )
            .collect();
        self.open_picker("Contexts · a add · e edit", PickerKind::Context, choices);
    }

    pub fn project_picker(&mut self) {
        let choices = std::iter::once(("All projects".into(), Value::Nav(Nav::Project(None))))
            .chain(self.filter.projects(self.data(), "").into_iter().map(|id| {
                (
                    self.data().project_path(id),
                    Value::Nav(Nav::Project(Some(id))),
                )
            }))
            .collect();
        self.open_picker(
            "Projects · D delete · R recover · a add · e edit · v preview",
            PickerKind::Project,
            choices,
        );
    }

    pub fn deleted_snippet_picker(&mut self) {
        let choices = self.vault.cached_deleted_snippets().map(|rows| {
            rows.map(|(id, title)| (format!("{title} (#{id})"), Value::DeletedSnippet(id)))
                .collect::<Vec<_>>()
        });
        match choices {
            None => {
                self.modal = Some(Modal::LoadingDeletedSnippets);
                self.request_history();
            }
            Some(rows) if rows.is_empty() => {
                self.modal = None;
                self.notice = "No deleted snippets to recover".into();
            }
            Some(rows) => self.open_picker(
                "Deleted snippets · Enter to recover",
                PickerKind::DeletedSnippets,
                rows,
            ),
        }
    }

    pub fn deleted_project_picker(&mut self) {
        let choices = self
            .vault
            .deleted_projects()
            .map(|(id, path)| (format!("{path} (#{id})"), Value::DeletedProject(id)))
            .collect();
        self.open_picker(
            "Deleted projects · Enter to recover",
            PickerKind::DeletedProjects,
            choices,
        );
    }

    pub fn move_picker(&mut self) -> Result<()> {
        let target = self.target()?;
        let choices = move_destinations(self.data(), target, self.filter.sort)
            .map(|(id, path)| (path, Value::Project(id)))
            .collect();
        match target {
            Target::Project(id) => self.open_picker(
                "Move to an active project",
                PickerKind::MoveProject(id),
                choices,
            ),
            Target::Snippet(id) => {
                let ids: Vec<_> = if self.focus == Pane::Middle && self.marks.count() != 0 {
                    self.marks.ids().collect()
                } else {
                    vec![id]
                };
                let title = if ids.len() == 1 {
                    "Move snippet to project".into()
                } else {
                    format!("Move {} snippets to project", ids.len())
                };
                self.open_picker(title, PickerKind::MoveSnippets(ids), choices);
            }
        }
        Ok(())
    }

    fn open_picker(
        &mut self,
        title: impl Into<String>,
        kind: PickerKind,
        choices: Vec<(String, Value)>,
    ) {
        self.modal = Some(Modal::picker(Picker::new(title, kind, choices)));
    }

    pub fn set_status(&mut self) -> Result<()> {
        let id = self.selected_snippet()?;
        self.open_picker(
            "Set status",
            PickerKind::SetStatus(id),
            status_choices().collect(),
        );
        Ok(())
    }

    pub fn status_filter(&mut self) {
        let choices = std::iter::once(("Any status".into(), Value::Status(None)))
            .chain(status_choices())
            .collect();
        self.open_picker("Filter status", PickerKind::FilterStatus, choices);
    }

    pub fn pick(&mut self, kind: &PickerKind, value: Value, key: K) -> Result<bool> {
        match key {
            K::Char('e' | 'v' | 'D') => return self.picker_detail(value, key),
            K::Enter => {}
            _ => return Ok(false),
        }
        match (kind, value) {
            (PickerKind::Context | PickerKind::Project, Value::Nav(nav)) => self.activate(nav),
            (PickerKind::DeletedSnippets, Value::DeletedSnippet(id)) => {
                let plan = self.vault.prepare_snippet_recovery(id)?;
                let message = if plan.needs_unfiled() {
                    format!("Original project unavailable. Recover snippet #{id} to Unfiled?")
                } else {
                    format!("Recover snippet #{id} as a new revision?")
                };
                self.modal = Some(Modal::Confirm(
                    message,
                    Confirm::RecoverSnippet(Box::new(plan)),
                ));
            }
            (PickerKind::DeletedProjects, Value::DeletedProject(id)) => {
                let (_, path) = self
                    .vault
                    .deleted_projects()
                    .find(|(key, _)| *key == id)
                    .ok_or_else(|| anyhow::anyhow!("Deleted project not found"))?;
                self.modal = Some(Modal::Confirm(
                    crate::tui::line(path),
                    Confirm::RecoverProject(id),
                ));
            }
            (PickerKind::FilterStatus, Value::Status(status)) => {
                self.filter.status = status;
                self.sync();
            }
            (PickerKind::SetStatus(id), Value::Status(Some(status))) => {
                self.vault.update(|data| {
                    data.snippets.get_mut(id).unwrap().status = status;
                    Ok(())
                })?;
                self.after_save("Status saved");
            }
            (PickerKind::MoveSnippets(ids), Value::Project(project)) => {
                self.vault.move_snippets(ids, project)?;
                if self.focus == Pane::Middle {
                    self.marks.clear();
                }
                self.after_save("Move saved");
            }
            (PickerKind::MoveProject(id), Value::Project(project)) => {
                self.vault
                    .update(|data| data.move_item(Target::Project(*id), project))?;
                self.after_save("Move saved");
            }
            _ => bail!("Unexpected picker selection"),
        }
        Ok(true)
    }

    fn picker_detail(&mut self, value: Value, key: K) -> Result<bool> {
        match (key, value) {
            (K::Char('e'), Value::Nav(Nav::Context(Some(i)))) => self.edit_context(i)?,
            (K::Char('e'), Value::Nav(Nav::Project(Some(id)))) => self.edit_project(id, false)?,
            (K::Char('v'), Value::Nav(Nav::Project(Some(id)))) => self.preview_project(id),
            (K::Char('D'), Value::Nav(Nav::Project(Some(id)))) => {
                self.confirm_delete_target(Target::Project(id))
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn status_choices() -> impl Iterator<Item = (String, Value)> {
    Status::ALL
        .into_iter()
        .map(|status| (status.label().into(), Value::Status(Some(status))))
}
