use crate::tui::{
    App,
    app::{Nav, Pane},
    labels::version_label,
    modal::{Confirm, Modal, Target},
};
use anyhow::{Context, Result, ensure};
use similar::TextDiff;
use snepit::{
    model::Id,
    template::{CopyMode, FillSession, RenderPlan},
};

impl App {
    pub fn target(&self) -> Result<Target> {
        if self.focus == Pane::Left {
            return match self.nav() {
                Some(Nav::Project(Some(id))) => Ok(Target::Project(id)),
                _ => anyhow::bail!("Select a project or move to the snippet pane"),
            };
        }
        Ok(Target::Snippet(self.selected_snippet()?))
    }

    pub fn selected_snippet(&self) -> Result<Id> {
        self.snippet_id().context("No snippet selected")
    }

    pub fn enter(&mut self) -> Result<()> {
        match self.focus {
            Pane::Left => {
                if let Some(nav) = self.nav() {
                    self.activate(nav);
                }
                Ok(())
            }
            Pane::Middle => self.edit(false),
            Pane::Right => self.preview_revision(),
        }
    }

    pub fn archive(&mut self) -> Result<()> {
        self.request_archive(self.target()?)
    }

    pub fn request_archive(&mut self, target: Target) -> Result<()> {
        let (kind, name, archived) = match target {
            Target::Project(id) => (
                "project",
                self.data().project_path(id),
                self.data()
                    .projects
                    .get(&id)
                    .context("Project is missing")?
                    .archived,
            ),
            Target::Snippet(id) => {
                let item = self
                    .data()
                    .snippets
                    .get(&id)
                    .context("Snippet is missing")?;
                ("snippet", item.title.clone(), item.archived)
            }
        };
        let verb = if archived { "Unarchive" } else { "Archive" };
        let message = format!(
            "{verb} {kind} ‘{}’? Its project path stays the same.",
            crate::tui::line(&name)
        );
        self.modal = Some(Modal::Confirm(message, Confirm::Archive(target, !archived)));
        Ok(())
    }

    fn set_archived(&mut self, target: Target, archived: bool) -> Result<()> {
        self.vault.update(|data| {
            let flag = match target {
                Target::Project(id) => {
                    &mut data
                        .projects
                        .get_mut(&id)
                        .context("Project is missing")?
                        .archived
                }
                Target::Snippet(id) => {
                    &mut data
                        .snippets
                        .get_mut(&id)
                        .context("Snippet is missing")?
                        .archived
                }
            };
            *flag = archived;
            Ok(())
        })?;
        if let Target::Project(id) = target
            && self.filter.project == Some(id)
        {
            self.filter.project = None;
        }
        self.after_save(if archived {
            "Archived (C shows archived items)"
        } else {
            "Restored to active items (C returns to active)"
        });
        Ok(())
    }

    pub fn confirm_marked_delete(&mut self) -> Result<()> {
        let ids: Vec<_> = self.marks.ids().collect();
        ensure!(!ids.is_empty(), "Mark snippets with b or Ctrl+a first");
        self.modal = Some(Modal::Confirm(
            format!(
                "Delete {} marked snippets from the live vault? Earlier encrypted revisions remain.",
                ids.len()
            ),
            Confirm::DeleteMarked(ids),
        ));
        Ok(())
    }

    pub fn confirm_delete(&mut self) -> Result<()> {
        self.confirm_delete_target(self.target()?);
        Ok(())
    }

    pub fn confirm_delete_target(&mut self, target: Target) {
        let message = match target {
            Target::Project(id) => super::super::line(&self.data().project_path(id)),
            Target::Snippet(id) => format!(
                "Delete '{}' from the live vault? Earlier encrypted revisions remain.",
                super::super::line(&self.data().snippets[&id].title)
            ),
        };
        self.modal = Some(Modal::Confirm(message, Confirm::Delete(target)));
    }

    pub fn confirm(&mut self, action: &Confirm) -> Result<()> {
        match action {
            Confirm::Discard => {
                self.vault.update(|data| {
                    data.draft = None;
                    Ok(())
                })?;
                self.after_save("Draft discarded from live vault");
            }
            Confirm::Restore(revision) => {
                self.vault.restore_body(revision)?;
                self.after_save("Earlier content restored as a new revision");
            }
            Confirm::Archive(target, archived) => self.set_archived(*target, *archived)?,
            Confirm::Delete(target) => self.delete(*target)?,
            Confirm::DeleteMarked(ids) => {
                self.vault.delete_snippets(ids)?;
                self.after_save(&format!(
                    "Deleted {} marked snippets; u to undo or R to recover",
                    ids.len()
                ));
            }
            Confirm::RecoverSnippet(plan) => {
                let id = self.vault.apply_snippet_recovery(plan)?;
                self.after_save(if plan.needs_unfiled() {
                    "Snippet recovered to Unfiled"
                } else {
                    "Snippet recovered from history"
                });
                self.focus_saved_snippet(id);
            }
            Confirm::RecoverProject(id) => {
                self.vault.recover_project(*id)?;
                self.after_save("Project and its contents recovered from history");
            }
        }
        Ok(())
    }

    fn delete(&mut self, target: Target) -> Result<()> {
        match target {
            Target::Project(id) => {
                self.vault.delete_project(id)?;
                self.after_save("Project deleted; w then R to recover it and its contents");
            }
            Target::Snippet(id) => {
                self.vault.delete_snippets(&[id])?;
                self.after_save("Snippet deleted; press R in Snippets to recover it");
            }
        }
        Ok(())
    }

    pub fn copy_text(&mut self, text: String) {
        // Terminals have different OSC 52 limits. P can still paste a large snippet internally.
        if text.len() > crate::tui::CLIPBOARD_LIMIT {
            self.notice =
                "Too large for terminal clipboard (P still works after snippet copy)".into();
        } else {
            self.clipboard = Some(text);
            self.notice = "Copy sent to terminal clipboard (requires OSC 52 support)".into();
        }
    }

    pub fn copy_visible(&mut self) -> Result<()> {
        match &self.modal {
            Some(Modal::Preview(preview)) => self.copy_text(preview.copy_body(self)?),
            None => return self.copy_or_fill(false),
            _ => {}
        }
        Ok(())
    }

    pub fn copy_or_fill(&mut self, force: bool) -> Result<()> {
        let id = self.selected_snippet()?;
        let item = &self.data().snippets[&id];
        let body = if item.expand_on_copy {
            let plan = RenderPlan::prepare(self.data(), id, &item.body)?;
            if force || !plan.inputs().is_empty() {
                let session = FillSession::new(self.data(), id, plan)?;
                self.modal = Some(Modal::Fill(Box::new(crate::tui::fill::Fill::new(
                    id, session,
                ))));
                self.notice.clear();
                return Ok(());
            }
            plan.render(&[])?
        } else {
            ensure!(!force, "Enable Template on the source first");
            item.body.clone()
        };
        self.copied = Some(item.clone());
        self.copy_text(body);
        Ok(())
    }

    pub fn copy_list(&mut self) {
        self.copy_text(
            self.snippets
                .iter()
                .map(|id| self.data().snippets[id].title.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }

    pub fn paste_snippet(&mut self) -> Result<()> {
        let destination = self.filter.project;
        self.check_creation_destination(destination)?;
        let mut item = self.copied.clone().context("Copy a snippet with y first")?;
        item.project = destination;
        item.archived = false;
        let mut id = 0;
        self.vault.update(|data| {
            id = data.add_snippet(item);
            Ok(())
        })?;
        self.after_save("Copied snippet saved as a new item");
        self.focus_saved_snippet(id);
        Ok(())
    }

    pub fn check_creation_destination(&self, destination: Option<Id>) -> Result<()> {
        ensure!(
            !self.filter.archived,
            "Press C to return to the active view before creating items"
        );
        self.data().check_active_destination(destination)
    }

    pub fn focus_saved_snippet(&mut self, id: Id) {
        self.select_snippet(id);
        self.focus = Pane::Middle;
        if self.snippet_id() != Some(id) {
            let item = &self.data().snippets[&id];
            let hint = if !item.archived {
                "; hidden by filters (Esc clears them)"
            } else if self.filter.matches_scope(self.data(), item) {
                "; C for archived snippets"
            } else {
                "; Esc then C for archived snippets"
            };
            self.notice.push_str(hint);
        }
    }

    pub fn preview(&mut self) -> Result<()> {
        if self.focus == Pane::Right {
            return self.preview_revision();
        }
        match self.target()? {
            Target::Project(id) => self.preview_project(id),
            Target::Snippet(id) => {
                let item = &self.data().snippets[&id];
                self.modal = Some(Modal::preview_with_copy(
                    &item.title,
                    item.body.clone(),
                    CopyMode::for_snippet(id, item),
                ));
            }
        }
        Ok(())
    }

    pub fn preview_project(&mut self, id: Id) {
        let data = self.data();
        let project = &data.projects[&id];
        let children = data
            .projects
            .values()
            .filter(|p| p.parent == Some(id))
            .map(|p| format!("  / {}{}", p.title, archived_label(p.archived)));
        let snippets = data
            .snippets
            .values()
            .filter(|s| s.project == Some(id))
            .map(|s| format!("  • {}{}", s.title, archived_label(s.archived)));
        let items = children.chain(snippets).collect::<Vec<_>>().join("\n");
        self.modal = Some(Modal::preview(
            &data.project_path(id),
            format!("{}\n\nDirect children:\n{items}", project.notes),
        ));
    }

    pub fn history_focus(&mut self) -> Result<()> {
        self.selected_snippet()?;
        self.focus = Pane::Right;
        self.request_history();
        self.notice =
            "History: Enter preview  •  x compare to current  •  R restore content".into();
        Ok(())
    }

    fn preview_revision(&mut self) -> Result<()> {
        let revision = self.revision().context("No version selected")?;
        let old = self.vault.version(revision)?;
        let copy = CopyMode::for_snippet(self.selected_snippet()?, &old);
        self.modal = Some(Modal::preview_with_copy(
            &format!("{} · {}", old.title, version_label(revision)),
            old.body,
            copy,
        ));
        Ok(())
    }

    pub fn compare(&mut self) -> Result<()> {
        let revision = self.revision().context("No version selected")?;
        let old = self.vault.version(revision)?;
        let current = self.snippet().context("No snippet selected")?;
        let diff = if old.body == current.body {
            "No content differences.".into()
        } else {
            TextDiff::from_lines(&old.body, &current.body)
                .unified_diff()
                .header("selected revision", "current content")
                .to_string()
        };
        self.modal = Some(Modal::preview("Compare content", diff));
        Ok(())
    }

    pub fn confirm_restore(&mut self) -> Result<()> {
        let revision = self.revision().context("No version selected")?.clone();
        self.modal = Some(Modal::Confirm(
            format!(
                "Restore content from {}? This adds a new revision.",
                &revision.hash()[..8]
            ),
            Confirm::Restore(revision),
        ));
        Ok(())
    }
}

fn archived_label(archived: bool) -> &'static str {
    if archived { " [archived]" } else { "" }
}
