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
        // Read before the title/answer field consumes Enter. A held key must not
        // advance the last input and immediately confirm the new preview.
        let enter = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none())));
        egui::CentralPanel::default()
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.colored_label(ui.visuals().hyperlink_color, "SNIPPET TEMPLATE");
                let review = self.preview.is_some();
                if review {
                    self.review(ui);
                } else {
                    self.prompt(ui);
                }
                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                }
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    let enabled = !review || !self.title.trim().is_empty();
                    let label = if review {
                        "Save & copy [Enter]"
                    } else {
                        "Next [Enter]"
                    };
                    let button = egui::Button::new(label).fill(ui.visuals().selection.bg_fill);
                    let next = ui.add_enabled(enabled, button).clicked();
                    if ui.button("Cancel [Esc]").clicked() {
                        return Action::Cancel;
                    }
                    if enabled && (next || enter) {
                        if review {
                            return Action::Confirm;
                        }
                        self.error = self
                            .advance()
                            .err()
                            .map_or_else(String::new, |e| e.to_string());
                        self.focus = true;
                    }
                    Action::Stay
                })
                .inner
            })
            .inner
    }

    fn review(&mut self, ui: &mut egui::Ui) {
        ui.heading("Review snippet");
        ui.add_space(8.0);
        let label = ui.strong("Title");
        let field = ui
            .add(egui::TextEdit::singleline(&mut self.title).desired_width(f32::INFINITY))
            .labelled_by(label.id);
        if std::mem::take(&mut self.focus) {
            field.request_focus();
        }
        ui.add_space(6.0);
        ui.strong("Preview");
        egui::Frame::group(ui.style())
            .fill(ui.visuals().code_bg_color)
            .show(ui, |ui| {
                egui::ScrollArea::both()
                    .max_height(ui.available_height() * 0.60)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(self.preview.as_deref().unwrap_or_default())
                                    .monospace(),
                            )
                            .extend(),
                        );
                    });
            });
    }

    fn prompt(&mut self, ui: &mut egui::Ui) {
        let input = &self.plan.inputs()[self.answers.len()];
        let label = ui.heading(&input.label);
        ui.weak(format!(
            "Input {} of {} · {}",
            self.answers.len() + 1,
            self.plan.inputs().len(),
            if input.required {
                "required"
            } else {
                "optional"
            }
        ));
        ui.add_space(6.0);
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
        super::feedback::copy(ctx, body.clone(), super::feedback::Target::Row(id));
        Ok(id)
    }
}
