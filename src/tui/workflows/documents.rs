use crate::tui::{
    App,
    app::{Nav, Pane},
    edit::{Document, Editor},
    modal::{Confirm, Modal, Target},
};
use anyhow::{Context as _, Result, ensure};
use snepit::model::{Context, Draft, Id, Project, Snippet};

impl App {
    fn editor(&mut self, document: Document, notes: bool, insert: bool) {
        self.modal = Some(Modal::Editor(Box::new(Editor::new(
            document, notes, insert,
        ))));
    }

    fn edit_item(&mut self, item: Draft, notes: bool) -> Result<()> {
        ensure!(
            self.data().draft.is_none(),
            "Resume the parked draft with U or discard it with X first"
        );
        let creating = matches!(item, Draft::Project(None, _) | Draft::Snippet(None, _));
        self.editor(Document::Item(item), notes, creating);
        Ok(())
    }

    pub fn add_at_selection(&mut self) -> Result<()> {
        if let Some(parent) = self.focused_project() {
            return self.create_project(Some(parent));
        }
        let destination = self.filter.project;
        self.check_creation_destination(destination)?;
        let mut tags = self.filter.tags.clone();
        if let Some(context) = self
            .filter
            .context
            .and_then(|i| self.data().contexts.get(i))
        {
            tags.extend(context.tags.iter().cloned());
        }
        let snippet = Snippet {
            tags,
            project: destination,
            status: self.filter.status.unwrap_or_default(),
            ..Snippet::default()
        };
        self.edit_item(Draft::Snippet(None, snippet), false)
    }

    pub fn create_project(&mut self, parent: Option<Id>) -> Result<()> {
        self.check_creation_destination(parent)?;
        let project = Project {
            parent,
            ..Project::default()
        };
        self.edit_item(Draft::Project(None, project), false)
    }

    pub fn edit(&mut self, notes: bool) -> Result<()> {
        if self.focus == Pane::Left
            && let Some(Nav::Context(Some(i))) = self.nav()
        {
            self.edit_context(i)?;
            return Ok(());
        }
        match self.target()? {
            Target::Project(id) => self.edit_project(id, notes),
            Target::Snippet(id) => self.edit_item(
                Draft::Snippet(Some(id), self.data().snippets[&id].clone()),
                notes,
            ),
        }
    }

    pub fn edit_project(&mut self, id: u64, notes: bool) -> Result<()> {
        self.edit_item(
            Draft::Project(Some(id), self.data().projects[&id].clone()),
            notes,
        )
    }

    pub fn edit_context(&mut self, i: usize) -> Result<()> {
        let context = self
            .data()
            .contexts
            .get(i)
            .context("Select a context first")?
            .clone();
        self.editor(Document::Context(Some(i), context), false, false);
        Ok(())
    }

    pub fn create_context(&mut self) {
        self.editor(
            Document::Context(
                None,
                Context {
                    name: String::new(),
                    tags: Default::default(),
                },
            ),
            false,
            false,
        );
    }

    pub fn scratch(&mut self) {
        self.scratch_open = false;
        self.editor(Document::Scratch(self.data().scratch.clone()), false, true);
    }

    pub fn resume_draft(&mut self) -> Result<()> {
        let draft = self.data().draft.clone().context("No parked draft")?;
        self.editor(Document::Item(draft), false, false);
        Ok(())
    }

    pub fn confirm_discard(&mut self) -> Result<()> {
        ensure!(self.data().draft.is_some(), "No parked draft");
        self.modal = Some(Modal::Confirm(
            "Discard the parked draft from the live vault? Earlier encrypted revisions remain."
                .into(),
            Confirm::Discard,
        ));
        Ok(())
    }

    pub fn leave_editor(&mut self, old: &Document, updated: Document) -> Result<()> {
        match updated {
            Document::Scratch(_) => {
                self.save_document(updated)?;
                self.scratch_open = true;
                self.notice = "Scratch saved and unfocused (\\ focus, Esc close)".into();
            }
            Document::Item(draft) if old != &Document::Item(draft.clone()) => {
                self.vault.update(|data| {
                    data.draft = Some(draft);
                    Ok(())
                })?;
                self.after_save("Draft parked (U resume, X discard)");
            }
            _ => {}
        }
        Ok(())
    }

    pub fn save_document(&mut self, document: Document) -> Result<()> {
        match document {
            Document::Item(draft) => self.save_item(draft),
            Document::Context(index, context) => {
                self.vault.update(|data| {
                    if let Some(i) = index {
                        data.contexts[i] = context;
                    } else {
                        data.contexts.push(context);
                    }
                    Ok(())
                })?;
                self.after_save("Context saved");
                Ok(())
            }
            Document::Scratch(text) => {
                self.vault.update(|data| {
                    data.scratch = text;
                    Ok(())
                })?;
                self.after_save("Scratch saved");
                Ok(())
            }
        }
    }

    fn save_item(&mut self, draft: Draft) -> Result<()> {
        let mut selected = None;
        self.vault.update(|data| {
            match draft {
                Draft::Snippet(Some(id), item) => {
                    let live = data
                        .snippets
                        .get_mut(&id)
                        .context("Snippet was deleted; discard this draft")?;
                    live.title = item.title;
                    live.body = item.body;
                    live.tags = item.tags;
                    live.notes = item.notes;
                    selected = Some(id);
                }
                Draft::Snippet(None, item) => selected = Some(data.add_snippet(item)),
                Draft::Project(Some(id), item) => {
                    let live = data
                        .projects
                        .get_mut(&id)
                        .context("Project was deleted; discard this draft")?;
                    live.title = item.title;
                    live.notes = item.notes;
                }
                Draft::Project(None, item) => {
                    data.add_project(item);
                }
            }
            data.draft = None;
            Ok(())
        })?;
        self.after_save("Saved to encrypted history");
        if let Some(id) = selected {
            self.focus_saved_snippet(id);
        }
        Ok(())
    }
}
