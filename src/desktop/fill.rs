use anyhow::{Context as _, Result, ensure};
use eframe::egui;
use snepit::{
    Vault,
    model::{Collection, Id, Snippet},
    template::RenderPlan,
};

/// Transient UI only. Nothing is parked in the vault while collecting answers.
pub struct Fill {
    source: Id,
    plan: RenderPlan,
    answers: Vec<String>,
    field: String,
    focus: bool,
    title: String,
    preview: Option<String>,
    error: String,
}

pub enum Action {
    Stay,
    Cancel,
    Confirm,
}

impl Fill {
    pub fn new(data: &Collection, source: Id, plan: RenderPlan) -> Result<Self> {
        let item = &data.snippets[&source];
        ensure!(item.expand_on_copy, "Enable Template on the source first");
        data.check_active_destination(item.project)?;
        let title = format!("{} — {}", item.title, plan.timestamp());
        let preview = if plan.inputs().is_empty() {
            Some(plan.render(&[])?)
        } else {
            None
        };
        Ok(Self {
            source,
            plan,
            answers: vec![],
            field: String::new(),
            focus: true,
            title,
            preview,
            error: String::new(),
        })
    }

    fn advance(&mut self) -> Result<()> {
        let input = &self.plan.inputs()[self.answers.len()];
        input.resolve(&self.field)?;
        self.answers.push(std::mem::take(&mut self.field));
        if self.answers.len() == self.plan.inputs().len() {
            match self.plan.render(&self.answers) {
                Ok(text) => self.preview = Some(text),
                Err(e) => {
                    self.field = self.answers.pop().unwrap();
                    return Err(e);
                }
            }
        }
        self.focus = true;
        Ok(())
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Action {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return Action::Cancel;
        }
        let mut action = Action::Stay;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Fill, copy & save");
            ui.label("Only confirm if you want these answers in the encrypted revision history and on your clipboard.");
            if let Some(body) = &self.preview {
                ui.label("New snippet title");
                let title = ui.text_edit_singleline(&mut self.title);
                if std::mem::take(&mut self.focus) { title.request_focus(); }
                ui.label("Exact result (not executed)");
                egui::ScrollArea::both().max_height(ui.available_height() * 0.65).show(ui, |ui| { ui.add(egui::Label::new(egui::RichText::new(body).monospace()).extend()); });
                if ui.add_enabled(!self.title.trim().is_empty(), egui::Button::new("Save & copy")).clicked() { action = Action::Confirm; }
            } else {
                self.prompt(ui);
            }
            if !self.error.is_empty() { ui.label(&self.error); }
            if ui.button("Cancel").clicked() { action = Action::Cancel; }
        });
        action
    }

    fn prompt(&mut self, ui: &mut egui::Ui) {
        let input = &self.plan.inputs()[self.answers.len()];
        ui.label(format!(
            "Input {} of {} · {}",
            self.answers.len() + 1,
            self.plan.inputs().len(),
            if input.required {
                "required"
            } else {
                "optional"
            }
        ));
        let label = ui.label(&input.label);
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut self.field)
                    .id_salt(self.answers.len())
                    .hint_text(input.default.as_deref().unwrap_or("")),
            )
            .labelled_by(label.id);
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        if ui.button("Next").clicked()
            || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            self.error = self
                .advance()
                .err()
                .map_or_else(String::new, |e| e.to_string());
            self.focus = true;
        }
    }

    pub fn save(&self, vault: &mut Vault, ctx: &egui::Context) -> Result<Id> {
        let body = self
            .preview
            .as_ref()
            .context("Preview the result before saving")?;
        ensure!(!self.title.trim().is_empty(), "Enter a title");
        let mut id = 0;
        vault.update(|c| {
            let source = c
                .snippets
                .get(&self.source)
                .context("Source no longer exists")?;
            id = c.add_snippet(Snippet {
                title: self.title.clone(),
                body: body.clone(),
                project: source.project,
                tags: source.tags.clone(),
                language: source.language.clone(),
                ..Default::default()
            });
            Ok(())
        })?;
        ctx.copy_text(body.clone());
        Ok(id)
    }
}
