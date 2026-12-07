use super::{Draft, Id, Vault, Workspace, egui, projects::Change};
use crate::confirm::{self, Accent, Decision, Prompt};
use anyhow::{Result, ensure};

#[derive(Clone)]
pub(super) enum VaultAction {
    DiscardDraft,
    Project(Change),
    ArchiveSnippet(Id, bool),
    DeleteProject(Id),
    DeleteMarked(super::Rc<[Id]>),
    DeleteSnippet(Id),
    RecoverSnippet(super::Rc<snepit::SnippetRecovery>),
}

impl VaultAction {
    fn prompt(&self, vault: &Vault) -> Option<Prompt> {
        let data = vault.collection();
        Some(match self {
            Self::Project(change) => change.prompt(vault),
            Self::ArchiveSnippet(id, archive) => Prompt::new(
                if *archive {
                    "Archive snippet?"
                } else {
                    "Unarchive snippet?"
                },
                data.snippets.get(id)?.title.clone(),
                "Only the archive flag changes. The snippet stays in its project.",
                if *archive {
                    "Archive snippet [Y]"
                } else {
                    "Unarchive snippet [Y]"
                },
            ),
            Self::DiscardDraft => {
                let subject = match &data.draft {
                    Some(Draft::Snippet(_, s)) => format!("Snippet: {}", s.title),
                    Some(Draft::Project(_, p, _)) => format!("Project: {}", p.title),
                    None => return None,
                };
                Prompt::new(
                    "Discard parked draft?",
                    subject,
                    "This removes the parked changes. It does not delete the saved item or its earlier revisions.",
                    "Discard draft [Y]",
                )
            }
            Self::DeleteSnippet(id) => Prompt::new(
                "Delete snippet?",
                format!("{} (#{id})", data.snippets.get(id)?.title),
                "Remove this snippet from the live vault. You can recover it from encrypted history.",
                "Delete snippet [Y]",
            ),
            Self::RecoverSnippet(plan) => Prompt::new(
                "Recover deleted snippet?",
                plan.title().to_owned(),
                if plan.needs_unfiled() {
                    "The original project is unavailable. Recover this snippet to Unfiled instead?"
                } else {
                    "Restore the snippet and its properties to their original location as a new revision."
                },
                "Recover snippet [Y]",
            ),
            Self::DeleteMarked(ids) => Prompt::new(
                "Delete marked snippets?",
                format!("{} marked for deletion", ids.len()),
                "This removes the marked snippets from the live vault. Earlier encrypted revisions remain.",
                "Delete marked [Y]",
            ),
            Self::DeleteProject(id) => Prompt::new(
                "Delete project?",
                data.project_path(*id),
                "This removes the project, its subprojects, and their snippets from the live vault. You can recover them from All projects.",
                "Delete project [Y]",
            ),
        })
    }

    pub(super) fn show(self, ctx: &egui::Context, app: &mut Workspace) {
        let Some(prompt) = self.prompt(&app.vault) else {
            app.confirmation = None;
            return;
        };
        let accent = match self {
            Self::RecoverSnippet(_) | Self::Project(_) | Self::ArchiveSnippet(..) => Accent::Normal,
            _ => Accent::Destructive,
        };
        match confirm::show(ctx, accent, prompt) {
            Decision::Pending => return,
            Decision::Cancel => {}
            Decision::Confirm => {
                if let Err(e) = self.apply(app) {
                    app.message = format!("{e:#}");
                }
            }
        }
        app.confirmation = None;
    }

    fn apply(self, app: &mut Workspace) -> Result<()> {
        match self {
            Self::Project(change) => {
                let message = change.apply(&mut app.vault)?;
                app.project_changed(message);
            }
            Self::ArchiveSnippet(id, archive) => {
                app.vault.update(|c| {
                    ensure!(
                        !matches!(c.draft, Some(Draft::Snippet(Some(target), _)) if target == id),
                        "Resume the affected draft first"
                    );
                    c.snippets
                        .get_mut(&id)
                        .ok_or_else(|| anyhow::anyhow!("Snippet is missing"))?
                        .archived = archive;
                    Ok(())
                })?;
                app.project_changed(if archive {
                    "Snippet archived."
                } else {
                    "Snippet returned to the active view."
                });
            }
            Self::DiscardDraft => {
                app.vault.update(|c| {
                    ensure!(c.draft.take().is_some(), "No parked draft");
                    Ok(())
                })?;
                app.message = "Draft discarded from the live vault.".into();
            }
            Self::DeleteSnippet(id) => {
                app.vault.delete_snippets(&[id])?;
                app.history.invalidate();
                app.message = "Snippet deleted. Shift+R in Snippets to recover it.".into();
            }
            Self::RecoverSnippet(plan) => {
                let id = app.vault.apply_snippet_recovery(&plan)?;
                app.selected = Some(id);
                app.pane = super::Pane::Snippets;
                app.scroll_cursor = true;
                app.history.invalidate();
                app.message = if plan.needs_unfiled() {
                    "Snippet recovered to Unfiled."
                } else {
                    "Snippet recovered from history."
                }
                .into();
                if !app.browser.snippets(&app.vault, &app.filter).contains(&id) {
                    app.message.push_str(" Hidden by the current filters.");
                }
            }
            Self::DeleteMarked(ids) => {
                app.vault.delete_snippets(&ids)?;
                app.marks.clear();
                app.history.invalidate();
                app.message = format!("Deleted {} marked snippets.", ids.len());
            }
            Self::DeleteProject(id) => {
                app.vault.delete_project(id)?;
                app.project_changed(
                    "Project deleted. Right-click All projects to recover it and its contents.",
                );
            }
        }
        Ok(())
    }
}
