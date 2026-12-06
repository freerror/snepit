use super::{Input, RenderPlan};
use crate::{
    Vault,
    model::{Collection, Id, Snippet},
};
use anyhow::{Context, Result, ensure};

/// Transient answers and review state. Only `save` writes to the vault.
pub struct FillSession {
    source: Id,
    plan: RenderPlan,
    answers: Vec<String>,
    pub title: String,
    preview: Option<String>,
}

impl FillSession {
    pub fn new(data: &Collection, source: Id, plan: RenderPlan) -> Result<Self> {
        let item = data
            .snippets
            .get(&source)
            .context("Source no longer exists")?;
        ensure!(item.expand_on_copy, "Enable Template on the source first");
        data.check_active_destination(item.project)?;
        let title = format!("{} — {}", item.title, plan.timestamp());
        let preview = plan
            .inputs()
            .is_empty()
            .then(|| plan.render(&[]))
            .transpose()?;
        Ok(Self {
            source,
            plan,
            answers: vec![],
            title,
            preview,
        })
    }

    pub fn prompt(&self) -> Option<(&Input, usize, usize)> {
        let inputs = self.plan.inputs();
        inputs
            .get(self.answers.len())
            .map(|i| (i, self.answers.len() + 1, inputs.len()))
    }

    pub fn answer(&mut self, text: &str) -> Result<()> {
        let (input, _, _) = self.prompt().context("No pending input")?;
        input.resolve(text)?;
        self.answers.push(text.to_owned());
        if self.answers.len() == self.plan.inputs().len() {
            match self.plan.render(&self.answers) {
                Ok(text) => self.preview = Some(text),
                Err(e) => {
                    self.answers.pop();
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub fn preview(&self) -> Option<&str> {
        self.preview.as_deref()
    }

    pub fn typing_text(&self) -> Result<String> {
        self.plan.render_for_typing(&self.answers)
    }

    pub fn save(&self, vault: &mut Vault) -> Result<Id> {
        let body = self.preview().context("Preview the result before saving")?;
        ensure!(!self.title.trim().is_empty(), "Enter a title");
        let mut id = 0;
        vault.update(|c| {
            let source = c
                .snippets
                .get(&self.source)
                .context("Source no longer exists")?;
            c.check_active_destination(source.project)?;
            id = c.add_snippet(Snippet {
                title: self.title.clone(),
                body: body.into(),
                project: source.project,
                tags: source.tags.clone(),
                language: source.language.clone(),
                ..Default::default()
            });
            Ok(())
        })?;
        Ok(id)
    }
}
